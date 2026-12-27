//! Main application window layout and controller for Shark GPUI.

#[path = "comfort.rs"]
mod comfort;
#[path = "features.rs"]
mod features;
#[path = "inspect.rs"]
mod inspect;
use inspect::{InspectKind, Inspection};
#[path = "productivity.rs"]
mod productivity;
#[path = "scrollbar.rs"]
mod scrollbar;
#[path = "tags_modal.rs"]
mod tags_modal;
#[path = "terminal.rs"]
mod terminal;
use productivity::{PowerKind, PowerPanel};
#[path = "storage.rs"]
mod storage;
use comfort::{Comfort, Panel, TransferRequest};
use features::{QuickLook, Tab, TaskState};
#[path = "advanced.rs"]
mod advanced;
#[path = "window_extras.rs"]
mod extras;
use crate::filesystem::{desktop, jobs};
use advanced::{DuplicateState, OtherPane, ToolDialog, ToolKind};
use std::collections::BTreeSet;

use super::updater::{self, Update};
use crate::filesystem::DirectoryCache;
use crate::filesystem::scanner::{ScanMessage, scan_directory_async};
use crate::models::file_entry::FileEntry;
use crate::navigation::history::NavigationHistory;
use crate::theme::{
    self, ButtonLook, RADIUS_ROW, RADIUS_SIDEBAR, RADIUS_THUMB, TITLE_BAR_HEIGHT, icon,
    icon_button, theme_button,
};
use crate::thumbnails::ThumbnailCache;
use gpui::{
    AnimationExt, AnyElement, ClickEvent, Context, CursorStyle, Div, ElementId, FocusHandle, Hsla,
    IntoElement, KeyDownEvent, MouseButton, MouseMoveEvent, Render, ResizeEdge, Role,
    ScrollWheelEvent, SharedString, Styled, UniformListScrollHandle, Window, actions, div, img,
    prelude::*, px, uniform_list,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

#[derive(Clone)]
struct DraggedFile {
    paths: std::rc::Rc<std::cell::RefCell<Vec<(PathBuf, bool)>>>,
    path: PathBuf,
    is_directory: bool,
    icon_name: &'static str,
    thumbnail: Option<PathBuf>,
}

struct DragPreview {
    file: DraggedFile,
    grab_offset: gpui::Point<gpui::Pixels>,
    theme: theme::ThemeColors,
}

impl Render for DragPreview {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.visual_viewport_bounds();
        let pointer = window.mouse_position();
        let width = px(184.);
        let height = px(62.);
        let x = if pointer.x + width + px(14.) > viewport.right() {
            -width - px(10.)
        } else {
            px(14.)
        };
        let y = if pointer.y + height + px(12.) > viewport.bottom() {
            -height - px(10.)
        } else {
            px(12.)
        };
        let preview = if let Some(path) = &self.file.thumbnail {
            img(path.clone())
                .size(px(48.))
                .object_fit(gpui::ObjectFit::Contain)
                .into_any_element()
        } else {
            img(SharedString::from(format!("{}.svg", self.file.icon_name)))
                .size(px(42.))
                .into_any_element()
        };
        div().size(px(1.)).relative().child(
            div()
                .absolute()
                .left(self.grab_offset.x + x)
                .top(self.grab_offset.y + y)
                .w(width)
                .h(height)
                .p_1()
                .pr_3()
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(9.))
                .border_1()
                .border_color(self.theme.surface_border)
                .bg(Hsla {
                    a: 1.,
                    ..self.theme.card
                })
                .shadow(theme::floating_panel_shadows(&self.theme))
                .child(
                    div()
                        .size(px(52.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .bg(self.theme.button_fill)
                        .overflow_hidden()
                        .child(preview),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(self.theme.text_primary)
                        .child(if self.file.paths.borrow().len() > 1 {
                            format!("{} items", self.file.paths.borrow().len())
                        } else {
                            self.file
                                .path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        }),
                ),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Grid,
    List,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Size,
    Modified,
    Type,
}

actions!(
    shark,
    [
        Back,
        Forward,
        Up,
        ToggleInspector,
        ToggleViewMode,
        ZoomIn,
        ZoomOut,
        SelectNext,
        SelectPrev,
        OpenSelected,
    ]
);

#[derive(Clone, Debug)]
pub struct PaletteItem {
    pub section: &'static str,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon_name: &'static str,
    pub shortcut: Option<&'static str>,
    pub action: PaletteAction,
}

pub use crate::config::{DateFilter, SizeFilter, TypeFilter};

#[derive(Clone, Debug)]
pub enum PaletteAction {
    Navigate(PathBuf),
    NewFolder,
    ToggleViewMode,
    ToggleHidden,
    ToggleInspector,
    OpenTerminal,
    OpenSettings,
    Refresh,
    OpenFile(PathBuf),
}

pub struct MainWindow {
    pub current_path: PathBuf,
    pub history: NavigationHistory,
    pub entries: Vec<FileEntry>,
    pub filtered_indices: Vec<usize>,
    pub search_query: String,
    pub selected_index: Option<usize>,
    selection: BTreeSet<PathBuf>,
    selection_anchor: Option<usize>,
    tabs: Vec<Tab>,
    active_tab: usize,
    comfort: Comfort,
    inspection: Option<Inspection>,
    power: Option<PowerPanel>,
    completions: Vec<PathBuf>,
    location_bounds: Option<gpui::Bounds<gpui::Pixels>>,
    productivity: crate::filesystem::productivity::Preferences,
    git_badges: std::collections::BTreeMap<PathBuf, String>,
    activity: Vec<String>,
    redo_stack: Vec<Vec<jobs::Undo>>,
    tools_bounds: Option<gpui::Bounds<gpui::Pixels>>,
    filter_bounds: Option<gpui::Bounds<gpui::Pixels>>,
    more_bounds: Option<gpui::Bounds<gpui::Pixels>>,
    popover_epoch: usize,
    settings_page: usize,
    compact_sidebar: bool,
    sidebar_visible: bool,
    settings_scroll: gpui::ScrollHandle,
    shortcut_scroll: gpui::ScrollHandle,
    scrollbar_drag: Option<scrollbar::ScrollDrag>,
    other_pane: Option<OtherPane>,
    active_on_right: bool,
    pinned: Vec<PathBuf>,
    saved_searches: Vec<crate::config::SavedSearch>,
    session_save: Option<gpui::Task<()>>,
    pending_scroll: Option<f32>,
    tool_dialog: Option<ToolDialog>,
    show_browser_tools: bool,
    duplicates: Option<DuplicateState>,
    extended_search: Option<(String, crate::filesystem::tools::Search)>,
    folder_sizes: std::collections::BTreeMap<PathBuf, Option<u64>>,
    folder_counts: std::collections::BTreeMap<PathBuf, usize>,
    counts_cancel: Arc<AtomicBool>,
    sizes_cancel: Arc<AtomicBool>,
    permission_draft: Option<u32>,
    undo_stack: Vec<Vec<jobs::Undo>>,
    operation: Option<TaskState>,
    quick_look: Option<QuickLook>,
    drives: Vec<desktop::Drive>,
    show_system_drives: bool,
    drives_loading: bool,
    drive_error: Option<String>,
    status_message: Option<String>,
    config_warning: Option<String>,
    network_mounts: Vec<PathBuf>,
    trash_origins: std::collections::BTreeMap<PathBuf, PathBuf>,
    server_input: Option<String>,
    server_password: String,
    server_password_focus: bool,
    selection_box: Option<(gpui::Point<gpui::Pixels>, gpui::Point<gpui::Pixels>)>,
    selection_box_base: BTreeSet<PathBuf>,
    row_bounds: std::collections::BTreeMap<PathBuf, Vec<gpui::Bounds<gpui::Pixels>>>,
    other_bounds: Option<gpui::Bounds<gpui::Pixels>>,

    context_menu: Option<(PathBuf, gpui::Point<gpui::Pixels>)>,
    folder_menu: Option<gpui::Point<gpui::Pixels>>,
    watcher: Option<crate::filesystem::watcher::FolderWatcher>,
    pending_select: Option<PathBuf>,
    journal_pending: Vec<crate::filesystem::journal::JournalEntry>,
    expanded_dirs: BTreeSet<PathBuf>,
    tree_children: std::collections::BTreeMap<PathBuf, Vec<FileEntry>>,
    show_col_permissions: bool,
    show_col_owner: bool,
    show_col_ext: bool,
    palette_ignore_junk: bool,
    palette_case_sensitive: bool,
    path_field: crate::ui::text_field::TextField,
    rename_field: crate::ui::text_field::TextField,
    properties_multi_count: usize,
    properties_owner: Option<(String, String)>,
    properties_link_target: Option<(PathBuf, bool)>,
    tags: std::collections::BTreeMap<PathBuf, Vec<String>>,
    tag_defs: Vec<crate::config::TagDef>,
    show_tag_manager: bool,
    tag_name_field: crate::ui::text_field::TextField,
    tag_new_color: &'static str,
    tag_editing_idx: Option<usize>,
    tags_collapsed: bool,
    more_favorites_open: bool,
    sidebar_hover: Option<(&'static str, f32)>,
    active_tag: Option<String>,
    terminal: terminal::TerminalDrawer,
    scan_error: Option<String>,
    pub view_mode: ViewMode,
    pub sort_by: SortBy,
    pub sort_reversed: bool,
    pub sort_folders_first: bool,
    pub type_filter: TypeFilter,
    pub date_filter: DateFilter,
    pub size_filter: SizeFilter,
    pub show_filter_menu: bool,
    pub show_more_menu: bool,
    pub enable_thumbnails: bool,
    pub show_inspector: bool,
    properties_entry: Option<FileEntry>,
    properties_size: Option<std::io::Result<u64>>,
    properties_cancel: Arc<AtomicBool>,
    pub zoom: f32,
    pub scroll_handle: UniformListScrollHandle,
    pub thumbnails: ThumbnailCache,
    pub dir_cache: DirectoryCache,
    pub scan_cancellable: Arc<AtomicBool>,
    pub scan_receiver: Option<Receiver<ScanMessage>>,
    pub total_items: usize,
    pub total_bytes: u64,
    pub focus_handle: FocusHandle,
    pub grid_cols: usize,
    pub show_hidden: bool,
    pub show_settings_modal: bool,
    update: Update,
    pub show_command_palette: bool,
    pub command_palette_query: String,
    pub command_palette_selected: usize,
    pub command_palette_has_query: bool,
    pub command_palette_search_epoch: usize,
    palette_search_results: Vec<FileEntry>,
    palette_search_cancel: Arc<AtomicBool>,
    palette_search_busy: bool,
    free_space: String,
    pub path_editing: bool,
    rename_target: Option<PathBuf>,
    path_select_all: bool,
    file_clipboard: Option<(Vec<PathBuf>, bool)>,
    drag_hover: Option<(PathBuf, gpui::Task<()>)>,
    drag_scroll: Option<gpui::Task<()>>,
    pub path_input_text: String,
    pub theme_mode: theme::ThemeMode,
    pub active_theme: theme::ThemeColors,
    pub font_size: f32,
    pub background_mode: String,
    pub blur_coordinator: Option<crate::platform::PlatformBlurCoordinator>,
    pub window_size: (i32, i32),
    appearance_subscription: Option<gpui::Subscription>,
    bounds_subscription: Option<gpui::Subscription>,
}

impl MainWindow {
    pub fn new(
        initial_path: PathBuf,
        cfg: crate::config::Config,
        config_warning: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let restored_config = cfg.clone();
        let cancellable = Arc::new(AtomicBool::new(false));
        let history = NavigationHistory::new(initial_path.clone());
        let dir_cache = DirectoryCache::new();

        let thumbnails = ThumbnailCache::new();
        let thumb_rx = thumbnails.ready_receiver();

        // Listen for completed background thumbnails to re-render rows smoothly
        cx.spawn(async move |this, cx| {
            while let Ok(_) = thumb_rx.recv().await {
                let _ = this.update(cx, |_, cx| {
                    cx.notify();
                });
            }
        })
        .detach();

        let is_frosted = cfg.background_mode != "solid";
        let theme_mode = match cfg.theme.as_str() {
            "light" => theme::ThemeMode::Light,
            "dark" => theme::ThemeMode::Dark,
            _ => theme::ThemeMode::System,
        };
        let initial_theme = match theme_mode {
            theme::ThemeMode::Light => theme::ThemeColors::light(is_frosted),
            _ => theme::ThemeColors::dark(is_frosted),
        };

        let mut win = Self {
            current_path: initial_path.clone(),
            history,
            entries: Vec::new(),
            filtered_indices: Vec::new(),
            search_query: String::new(),
            selected_index: None,
            selection: BTreeSet::new(),
            selection_anchor: None,
            tabs: vec![Tab {
                path: initial_path.clone(),
                history: NavigationHistory::new(initial_path.clone()),
                selection: BTreeSet::new(),
                scroll: UniformListScrollHandle::new(),
            }],
            inspection: None,
            power: None,
            completions: vec![],
            location_bounds: None,
            productivity: cfg.productivity.clone(),
            git_badges: Default::default(),
            activity: vec![],
            redo_stack: vec![],
            tools_bounds: None,
            filter_bounds: None,
            more_bounds: None,
            popover_epoch: 0,
            settings_page: 0,
            compact_sidebar: false,
            sidebar_visible: true,
            settings_scroll: gpui::ScrollHandle::new(),
            shortcut_scroll: gpui::ScrollHandle::new(),
            scrollbar_drag: None,
            comfort: Comfort {
                panel_focus: Some(cx.focus_handle()),
                shortcuts: cfg.shortcuts.clone(),
                reduced_motion: cfg.reduced_motion,
                high_contrast: cfg.high_contrast,
                ..Comfort::default()
            },
            active_tab: 0,
            undo_stack: Vec::new(),
            operation: None,
            quick_look: None,
            other_pane: None,
            active_on_right: false,
            pinned: cfg.bookmarks.clone(),
            saved_searches: cfg.saved_searches.clone(),
            session_save: None,
            pending_scroll: None,
            tool_dialog: None,
            show_browser_tools: false,
            duplicates: None,
            extended_search: None,
            folder_sizes: Default::default(),
            folder_counts: Default::default(),
            counts_cancel: Arc::new(AtomicBool::new(false)),
            sizes_cancel: Arc::new(AtomicBool::new(false)),
            permission_draft: None,
            drives: Vec::new(),
            show_system_drives: false,
            drives_loading: false,
            drive_error: None,
            status_message: None,
            config_warning,
            network_mounts: Vec::new(),
            trash_origins: Default::default(),
            server_input: None,
            server_password: String::new(),
            server_password_focus: false,
            selection_box: None,
            selection_box_base: BTreeSet::new(),
            row_bounds: Default::default(),
            other_bounds: None,

            context_menu: None,
            folder_menu: None,
            watcher: None,
            pending_select: None,
            journal_pending: crate::filesystem::journal::load(),
            expanded_dirs: BTreeSet::new(),
            tree_children: Default::default(),
            show_col_permissions: cfg.show_col_permissions,
            show_col_owner: cfg.show_col_owner,
            show_col_ext: cfg.show_col_ext,
            palette_ignore_junk: true,
            palette_case_sensitive: false,
            path_field: crate::ui::text_field::TextField::new(""),
            rename_field: crate::ui::text_field::TextField::new(""),
            properties_multi_count: 0,
            properties_owner: None,
            properties_link_target: None,
            tags: cfg.tags,
            tag_defs: cfg.tag_defs,
            show_tag_manager: false,
            tag_name_field: crate::ui::text_field::TextField::new(""),
            tag_new_color: "0a84ff",
            tag_editing_idx: None,
            tags_collapsed: false,
            more_favorites_open: false,
            sidebar_hover: None,
            active_tag: None,
            terminal: terminal::TerminalDrawer::default(),
            scan_error: None,
            view_mode: if cfg.view_mode == "list" {
                ViewMode::List
            } else {
                ViewMode::Grid
            },
            sort_by: match cfg.sort_by.as_str() {
                "size" => SortBy::Size,
                "modified" => SortBy::Modified,
                "type" => SortBy::Type,
                _ => SortBy::Name,
            },
            sort_reversed: cfg.sort_reversed,
            sort_folders_first: cfg.sort_folders_first,
            type_filter: cfg.type_filter,
            date_filter: cfg.date_filter,
            size_filter: cfg.size_filter,
            show_filter_menu: false,
            show_more_menu: false,
            enable_thumbnails: cfg.enable_thumbnails,
            show_inspector: false,
            properties_entry: None,
            properties_size: None,
            properties_cancel: Arc::new(AtomicBool::new(false)),
            zoom: cfg.zoom.clamp(60., 300.),
            scroll_handle: UniformListScrollHandle::new(),
            thumbnails,
            dir_cache,
            scan_cancellable: cancellable,
            scan_receiver: None,
            total_items: 0,
            total_bytes: 0,
            focus_handle: cx.focus_handle(),
            grid_cols: 8,
            show_hidden: cfg.show_hidden,
            show_settings_modal: false,
            update: Update::Idle,
            show_command_palette: false,
            command_palette_query: String::new(),
            command_palette_selected: 0,
            command_palette_has_query: false,
            command_palette_search_epoch: 0,
            palette_search_results: Vec::new(),
            palette_search_cancel: Arc::new(AtomicBool::new(false)),
            palette_search_busy: false,
            free_space: String::new(),
            path_editing: false,
            rename_target: None,
            path_select_all: false,
            file_clipboard: None,
            drag_hover: None,
            drag_scroll: None,
            path_input_text: String::new(),
            theme_mode,
            active_theme: initial_theme,
            font_size: cfg.font_size,
            background_mode: cfg.background_mode.clone(),
            blur_coordinator: None,
            window_size: (cfg.window_width, cfg.window_height),
            appearance_subscription: None,
            bounds_subscription: None,
        };

        win.navigate_to(initial_path, cx);
        win.restore_session(&restored_config, cx);
        cx.on_release(|this, _| {
            this.save_session();
            this.scan_cancellable.store(true, Ordering::Relaxed);
            this.sizes_cancel.store(true, Ordering::Relaxed);
            this.counts_cancel.store(true, Ordering::Relaxed);
            this.palette_search_cancel.store(true, Ordering::Relaxed);
        })
        .detach();
        win.load_drives(cx);
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(5))
                    .await;
                if view.update(cx, |this, cx| this.load_drives(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        win
    }

    pub(crate) fn finish_startup(&mut self, window: &Window) {
        if self.background_mode != "solid" {
            let (width, height) = self.window_size;
            let coordinator =
                crate::platform::PlatformBlurCoordinator::try_init(window, width, height);
            log::debug!("Shark blur backend: {:?}", coordinator.status());
            self.blur_coordinator = Some(coordinator);
        }
        self.dir_cache.warm_favorites();
    }

    #[inline]
    pub fn entry_at(&self, idx: usize) -> Option<&FileEntry> {
        self.filtered_indices
            .get(idx)
            .and_then(|&i| self.entries.get(i))
    }

    #[inline]
    pub fn filtered_count(&self) -> usize {
        self.filtered_indices.len()
    }

    /// Navigate to a new directory path and start scanning.
    pub fn navigate_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.compact_sidebar = false;
        if path != self.current_path {
            self.save_config();
        }
        // Cancel any active directory scanner
        self.scan_cancellable.store(true, Ordering::Relaxed);
        self.sizes_cancel.store(true, Ordering::Relaxed);
        self.counts_cancel.store(true, Ordering::Relaxed);
        self.extended_search = None;
        self.pending_scroll = None;
        self.folder_sizes.clear();
        self.folder_counts.clear();
        self.schedule_session_save(cx);
        let new_cancellable = Arc::new(AtomicBool::new(false));
        self.scan_cancellable = new_cancellable.clone();

        self.history.navigate_to(path.clone());
        self.current_path = path.clone();
        self.load_folder_view();
        self.selected_index = None;
        self.selection.clear();
        self.selection_anchor = None;
        self.selection_box = None;
        self.quick_look = None;
        self.context_menu = None;
        self.folder_menu = None;
        self.expanded_dirs.clear();
        self.tree_children.clear();
        self.close_properties();
        self.path_editing = false;
        self.rename_target = None;
        self.active_tag = None;
        self.scan_error = None;
        self.search_query.clear();
        self.show_filter_menu = false;
        self.show_more_menu = false;
        self.scroll_handle = UniformListScrollHandle::new();
        self.refresh_free_space(cx);
        self.start_watcher(&path, cx);

        self.trash_origins.clear();
        self.comfort.trash_dates.clear();
        if path == Path::new("recent:///") {
            self.entries.clear();
            self.filtered_indices.clear();
            self.total_items = 0;
            self.total_bytes = 0;
            cx.notify();
            let job = cx
                .background_executor()
                .spawn(async move { crate::filesystem::recent::load_recent() });
            cx.spawn(async move |view, cx| {
                let items = job.await;
                let _ = view.update(cx, |this, cx| {
                    if new_cancellable.load(Ordering::Relaxed) {
                        return;
                    }
                    this.total_bytes = items.iter().map(|e| e.size).sum();
                    this.total_items = items.len();
                    this.entries = items;
                    this.sort_and_filter();
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        if path == jobs::trash_root().join("files") {
            let _ = std::fs::create_dir_all(&path);
            self.load_trash_origins(cx);
        }

        // 1. Instant zero-latency display from DirectoryCache (KDE Dolphin / GNOME Files style)
        if let Some(cached) = self.dir_cache.get(&path) {
            self.entries = (*cached.entries).clone();
            self.total_items = cached.total_items;
            self.total_bytes = cached.total_bytes;
            self.sort_and_filter();
            cx.notify();

            // If the folder on disk hasn't modified, we're completely done in 0ms!
            if self.dir_cache.is_fresh(&path) {
                self.start_folder_counts(cx);
                return;
            }
        } else {
            // Uncached directory: reset entries to receive progressive stream
            self.entries.clear();
            self.filtered_indices.clear();
            self.total_items = 0;
            self.total_bytes = 0;
            cx.notify();
        }

        let (sender, receiver) = channel();
        self.scan_receiver = Some(receiver);

        // High-speed POSIX getdents64 background scanner
        scan_directory_async(path, new_cancellable, sender);

        // Start async task to receive batches reactively
        self.poll_scanner(cx);
    }

    fn poll_scanner(&mut self, cx: &mut Context<Self>) {
        let cancellable = self.scan_cancellable.clone();

        cx.spawn(async move |this, cx| {
            let mut first_batch = true;
            loop {
                if cancellable.load(Ordering::Relaxed) {
                    break;
                }

                // Check messages from scanner
                let mut batches = Vec::new();
                let mut completed = None;
                let mut error = None;

                let should_continue = this.update(cx, |win, _| {
                    if let Some(ref rx) = win.scan_receiver {
                        while let Ok(msg) = rx.try_recv() {
                            match msg {
                                ScanMessage::Batch(batch) => batches.push(batch),
                                ScanMessage::Completed {
                                    total_items,
                                    total_bytes,
                                } => {
                                    completed = Some((total_items, total_bytes));
                                }
                                ScanMessage::Error(message) => error = Some(message),
                            }
                        }
                    }
                    !cancellable.load(Ordering::Relaxed)
                });

                if should_continue.is_err() || !should_continue.unwrap() {
                    break;
                }

                let finished = completed.is_some() || error.is_some();
                if !batches.is_empty() || finished {
                    let replace_cached = first_batch;
                    first_batch = false;
                    let _ = this.update(cx, |win, cx| {
                        win.scan_error = error;
                        if replace_cached {
                            win.entries.clear();
                        }
                        for batch in batches {
                            win.entries.extend(batch);
                        }
                        if let Some((items, bytes)) = completed {
                            if let Some(offset) = win.pending_scroll.take() {
                                win.scroll_handle
                                    .0
                                    .borrow()
                                    .base_handle
                                    .set_offset(gpui::point(px(0.), px(offset)));
                            }
                            win.total_items = items;
                            win.total_bytes = bytes;
                            // Update directory cache
                            if win.extended_search.is_none() {
                                win.dir_cache.insert(
                                    win.current_path.clone(),
                                    win.entries.clone(),
                                    items,
                                    bytes,
                                );
                            }
                        }
                        win.sort_and_filter();
                        win.apply_pending_select();
                        if completed.is_some() {
                            win.start_folder_counts(cx);
                        }
                        cx.notify();
                    });
                }

                if finished {
                    break;
                }

                // Smooth 8ms polling during scanning
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(8))
                    .await;
            }
        })
        .detach();
    }

    pub(super) fn start_folder_counts(&mut self, cx: &mut Context<Self>) {
        self.counts_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.counts_cancel = cancel.clone();
        let show_hidden = self.show_hidden;
        let dirs: Vec<PathBuf> = self
            .entries
            .iter()
            .filter(|e| e.is_directory)
            .filter(|e| {
                let s = e.path.to_string_lossy();
                !s.starts_with("/proc") && !s.starts_with("/sys") && !s.starts_with("/dev")
            })
            .filter(|e| !self.folder_counts.contains_key(&e.path))
            .map(|e| e.path.clone())
            .take(128)
            .collect();
        if dirs.is_empty() {
            return;
        }
        let job = cx.background_executor().spawn(async move {
            let mut results = Vec::with_capacity(dirs.len());
            for dir in dirs {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(rd) = std::fs::read_dir(&dir) else {
                    continue;
                };
                let mut count = 0usize;
                for item in rd.flatten() {
                    if !show_hidden
                        && item
                            .file_name()
                            .to_str()
                            .is_some_and(|n| n.starts_with('.'))
                    {
                        continue;
                    }
                    count += 1;
                    if count >= 10_000 {
                        break;
                    }
                }
                results.push((dir, count));
            }
            results
        });
        let expected_cancel = self.counts_cancel.clone();
        cx.spawn(async move |view, cx| {
            let results = job.await;
            if results.is_empty() || expected_cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = view.update(cx, |this, cx| {
                if expected_cancel.load(Ordering::Relaxed) {
                    return;
                }
                for (path, count) in results {
                    this.folder_counts.insert(path, count);
                }
                if this.sort_by == SortBy::Size {
                    this.sort_and_filter();
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn has_active_filters(&self) -> bool {
        self.type_filter != TypeFilter::All
            || self.date_filter != DateFilter::Any
            || self.size_filter != SizeFilter::Any
            || self.extended_search.is_some()
    }

    pub fn reset_filters(&mut self, cx: &mut Context<Self>) {
        self.type_filter = TypeFilter::All;
        self.date_filter = DateFilter::Any;
        self.size_filter = SizeFilter::Any;
        if self.extended_search.is_some() {
            self.refresh(cx);
        }
        self.filters_changed(cx);
    }

    fn filters_changed(&mut self, cx: &mut Context<Self>) {
        self.selected_index = None;
        self.sort_and_filter();
        self.save_config();
        cx.notify();
    }

    /// Sort and filter entries in-place using zero-allocation index mapping.
    pub fn sort_and_filter(&mut self) {
        let sort_by = self.sort_by;
        let reversed = self.sort_reversed;
        let q = self.search_query.trim().to_lowercase();
        let show_hidden = self.show_hidden;
        let type_filter = self.type_filter;
        let date_filter = self.date_filter;
        let size_filter = self.size_filter;

        self.filtered_indices.clear();
        for (i, e) in self.entries.iter().enumerate() {
            if !show_hidden && e.is_hidden {
                continue;
            }
            if !q.is_empty() && !e.name_lower.contains(&q) {
                continue;
            }
            if self
                .extended_search
                .as_ref()
                .is_some_and(|(_, search)| !search.matches(e))
            {
                continue;
            }

            if let Some(tag) = self.active_tag.as_deref()
                && !self
                    .tags
                    .get(&e.path)
                    .is_some_and(|tags| tags.iter().any(|value| value == tag))
            {
                continue;
            }

            // Type filter
            match type_filter {
                TypeFilter::All => {}
                TypeFilter::Folders => {
                    if !e.is_directory {
                        continue;
                    }
                }
                TypeFilter::Documents => {
                    if e.is_directory
                        || !matches!(
                            e.content_type,
                            "application/pdf"
                                | "application/vnd.document"
                                | "text/plain"
                                | "text/markdown"
                                | "text/csv"
                        )
                    {
                        continue;
                    }
                }
                TypeFilter::Images => {
                    if e.is_directory || !e.content_type.starts_with("image/") {
                        continue;
                    }
                }
                TypeFilter::Media => {
                    if e.is_directory
                        || (!e.content_type.starts_with("video/")
                            && !e.content_type.starts_with("audio/"))
                    {
                        continue;
                    }
                }
                TypeFilter::Code => {
                    if e.is_directory
                        || e.content_type == "text/x-log"
                        || (!e.content_type.starts_with("text/x-")
                            && !matches!(
                                e.content_type,
                                "application/javascript"
                                    | "application/json"
                                    | "application/toml"
                                    | "application/yaml"
                                    | "application/xml"
                                    | "application/x-shellscript"
                                    | "application/x-sqlite3"
                                    | "text/html"
                                    | "text/css"
                            ))
                    {
                        continue;
                    }
                }
                TypeFilter::Archives => {
                    if e.is_directory
                        || (!e.content_type.contains("archive")
                            && !e.content_type.contains("zip")
                            && !e.content_type.contains("tar")
                            && e.content_type != "application/x-rpm")
                    {
                        continue;
                    }
                }
            }

            // Size filter
            match size_filter {
                SizeFilter::Any => {}
                SizeFilter::Small => {
                    if e.is_directory || e.size >= 1024 * 1024 {
                        continue;
                    }
                }
                SizeFilter::Medium => {
                    if e.is_directory || e.size < 1024 * 1024 || e.size > 100 * 1024 * 1024 {
                        continue;
                    }
                }
                SizeFilter::Large => {
                    if e.is_directory || e.size <= 100 * 1024 * 1024 {
                        continue;
                    }
                }
            }

            // Date Modified filter
            if date_filter != DateFilter::Any {
                if let Some(mod_time) = e.modified {
                    let pass = match date_filter {
                        DateFilter::Any => true,
                        DateFilter::Today => {
                            let today = chrono::Local::now().date_naive();
                            chrono::DateTime::<chrono::Local>::from(mod_time).date_naive() == today
                        }
                        DateFilter::Last7Days => mod_time
                            .elapsed()
                            .is_ok_and(|elapsed| elapsed.as_secs() <= 7 * 86400),
                        DateFilter::Last30Days => mod_time
                            .elapsed()
                            .is_ok_and(|elapsed| elapsed.as_secs() <= 30 * 86400),
                        DateFilter::ThisYear => mod_time
                            .elapsed()
                            .is_ok_and(|elapsed| elapsed.as_secs() <= 365 * 86400),
                    };
                    if !pass {
                        continue;
                    }
                } else {
                    continue;
                }
            }

            self.filtered_indices.push(i);
        }

        // Sort indices by referencing entries directly (ZERO CLONING)
        let entries = &self.entries;
        let sort_folders_first = self.sort_folders_first;
        let folder_sizes = &self.folder_sizes;
        let folder_counts = &self.folder_counts;

        self.filtered_indices.sort_by(|&a_idx, &b_idx| {
            let a = &entries[a_idx];
            let b = &entries[b_idx];

            if sort_folders_first && a.is_directory != b.is_directory {
                return b.is_directory.cmp(&a.is_directory);
            }
            let cmp = match sort_by {
                SortBy::Size if a.is_directory && b.is_directory => {
                    match (
                        folder_sizes.get(&a.path).copied().flatten(),
                        folder_sizes.get(&b.path).copied().flatten(),
                    ) {
                        (Some(sa), Some(sb)) => sa.cmp(&sb),
                        _ => {
                            let ca = folder_counts.get(&a.path).copied().unwrap_or(0);
                            let cb = folder_counts.get(&b.path).copied().unwrap_or(0);
                            ca.cmp(&cb)
                        }
                    }
                    .then_with(|| crate::utils::natural_cmp(&a.name, &b.name))
                }
                _ => Self::compare_browser_entries(
                    a,
                    b,
                    sort_by,
                    false,
                    sort_folders_first,
                    folder_sizes,
                )
                .then_with(|| crate::utils::natural_cmp(&a.name, &b.name)),
            };
            if reversed { cmp.reverse() } else { cmp }
        });
    }

    pub(super) fn refresh_free_space(&mut self, cx: &mut Context<Self>) {
        let path = self.current_path.clone();
        let check = path.clone();
        let job = cx
            .background_executor()
            .spawn(async move { crate::utils::get_disk_free_space(&path) });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                if this.current_path == check {
                    this.free_space = result.unwrap_or_default();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        self.show_hidden = !self.show_hidden;
        self.sort_and_filter();
        self.refresh_other(cx);
        self.save_config();
        cx.notify();
    }

    pub fn compare_browser_entries(
        a: &FileEntry,
        b: &FileEntry,
        sort_by: SortBy,
        reversed: bool,
        sort_folders_first: bool,
        sizes: &std::collections::BTreeMap<PathBuf, Option<u64>>,
    ) -> std::cmp::Ordering {
        if sort_folders_first && a.is_directory != b.is_directory {
            return b.is_directory.cmp(&a.is_directory);
        }
        let cmp = match sort_by {
            SortBy::Name => crate::utils::natural_cmp(&a.name, &b.name),
            SortBy::Size => {
                let size = |entry: &FileEntry| {
                    if entry.is_directory {
                        sizes.get(&entry.path).copied().flatten().unwrap_or(0)
                    } else {
                        entry.size
                    }
                };
                size(a).cmp(&size(b))
            }
            SortBy::Modified => a.modified.cmp(&b.modified),
            SortBy::Type => a.content_type.cmp(b.content_type),
        };
        if reversed { cmp.reverse() } else { cmp }
    }

    pub fn commit_path_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.rename_target.as_ref() {
            match crate::filesystem::operations::rename_path(path, &self.path_input_text) {
                Ok(target) => {
                    if target != *path {
                        if let Ok(undo) = jobs::record_move(path.clone(), target) {
                            self.redo_stack.clear();
                            self.activity.push(format!("Renamed {}", path.display()));
                            self.push_undo(vec![undo]);
                        }
                    }
                    self.rename_target = None;
                    self.path_editing = false;
                    self.refresh(cx);
                }
                Err(error) => {
                    drop(window.prompt(
                        gpui::PromptLevel::Warning,
                        "Could not rename item",
                        Some(&error),
                        &["ok"],
                        cx,
                    ));
                }
            }
            return;
        }
        let raw = self.path_input_text.trim();
        let expanded = if raw.starts_with("~/") || raw == "~" {
            if let Some(home) = dirs::home_dir() {
                if raw == "~" {
                    home
                } else {
                    home.join(&raw[2..])
                }
            } else {
                PathBuf::from(raw)
            }
        } else {
            PathBuf::from(raw)
        };

        if expanded.exists() {
            if expanded.is_dir() {
                self.navigate_to(expanded, cx);
            } else {
                self.open_path_with_status(&expanded, cx);
            }
        }
        self.path_editing = false;
        cx.notify();
    }

    pub fn create_new_folder(&mut self, cx: &mut Context<Self>) {
        use crate::filesystem::operations::get_unique_path;
        let target = get_unique_path(&self.current_path, "New Folder");
        let name = target.file_name().unwrap().to_string_lossy().to_string();

        if crate::filesystem::operations::create_folder(&self.current_path, &name).is_ok() {
            self.redo_stack.clear();
            self.activity.push(format!("Created folder {name}"));
            self.dir_cache.invalidate(&self.current_path);
            self.refresh(cx);
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.dir_cache.invalidate(&self.current_path);
        self.navigate_to(self.current_path.clone(), cx);
        self.refresh_other(cx);
    }

    pub fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(idx) = self.selected_index {
            if let Some(entry) = self.entry_at(idx) {
                if entry.is_directory {
                    let target = entry.path.clone();
                    self.navigate_to(target, cx);
                } else {
                    let path = entry.path.clone();
                    self.open_path_with_status(&path, cx);
                }
            }
        }
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.history.can_go_back() {
            if let Some(prev) = self.history.go_back() {
                let history = self.history.clone();
                self.navigate_to(prev, cx);
                self.history = history;
            }
        }
    }

    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        if self.history.can_go_forward() {
            if let Some(next) = self.history.go_forward() {
                let history = self.history.clone();
                self.navigate_to(next, cx);
                self.history = history;
            }
        }
    }

    pub fn go_up(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.current_path.parent().map(Path::to_path_buf) {
            self.navigate_to(parent, cx);
        }
    }

    pub fn set_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        self.view_mode = mode;
        self.save_config();
        cx.notify();
    }

    pub fn toggle_inspector(&mut self, cx: &mut Context<Self>) {
        if self.show_inspector {
            self.close_properties();
        } else {
            self.show_inspector = true;
            self.properties_size = None;
            self.properties_owner = None;
            self.properties_link_target = None;
            let selected = self.selected_paths();
            self.properties_multi_count = selected.len();
            if selected.len() > 1 {
                self.properties_entry = None;
                let cancel = Arc::new(AtomicBool::new(false));
                self.properties_cancel = cancel.clone();
                let worker_cancel = cancel.clone();
                let task = cx.background_executor().spawn(async move {
                    let mut total = 0u64;
                    for path in selected {
                        if worker_cancel.load(Ordering::Relaxed) {
                            return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
                        }
                        if let Ok(meta) = path.symlink_metadata() {
                            if meta.is_dir() {
                                total = total.saturating_add(
                                    crate::filesystem::operations::folder_size(
                                        &path,
                                        &worker_cancel,
                                    )?,
                                );
                            } else {
                                total = total.saturating_add(meta.len());
                            }
                        }
                    }
                    Ok(total)
                });
                cx.spawn(async move |view, cx| {
                    let size = task.await;
                    if !cancel.load(Ordering::Relaxed) {
                        let _ = view.update(cx, |this, cx| {
                            this.properties_size = Some(size);
                            cx.notify();
                        });
                    }
                })
                .detach();
            } else {
                self.properties_entry = self
                    .selected_index
                    .and_then(|index| self.entry_at(index))
                    .cloned()
                    .or_else(|| FileEntry::from_path(&self.current_path).ok());
                let path = self
                    .properties_entry
                    .as_ref()
                    .map_or_else(|| self.current_path.clone(), |entry| entry.path.clone());
                let is_dir = self
                    .properties_entry
                    .as_ref()
                    .is_none_or(|e| e.is_directory);
                let is_link = self.properties_entry.as_ref().is_some_and(|e| e.is_symlink);
                let cancel = Arc::new(AtomicBool::new(false));
                self.properties_cancel = cancel.clone();
                let worker_cancel = cancel.clone();
                let task = cx.background_executor().spawn(async move {
                    let size = if is_dir {
                        Some(crate::filesystem::operations::folder_size(
                            &path,
                            &worker_cancel,
                        ))
                    } else {
                        None
                    };
                    let owner = {
                        use std::os::unix::fs::MetadataExt;
                        path.symlink_metadata()
                            .ok()
                            .map(|m| crate::utils::resolve_owner_group(m.uid(), m.gid()))
                    };
                    let link_target = if is_link {
                        std::fs::read_link(&path).ok().map(|target| {
                            let resolved = if target.is_absolute() {
                                target.clone()
                            } else {
                                path.parent().unwrap_or(Path::new("/")).join(&target)
                            };
                            let broken = !resolved.exists();
                            (target, broken)
                        })
                    } else {
                        None
                    };
                    (size, owner, link_target)
                });
                cx.spawn(async move |view, cx| {
                    let (size, owner, link_target) = task.await;
                    if !cancel.load(Ordering::Relaxed) {
                        let _ = view.update(cx, |this, cx| {
                            this.properties_size = size;
                            this.properties_owner = owner;
                            this.properties_link_target = link_target;
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn close_properties(&mut self) {
        self.show_inspector = false;
        self.permission_draft = None;
        self.properties_entry = None;
        self.properties_cancel.store(true, Ordering::Relaxed);
    }

    pub fn toggle_sort(&mut self, column: SortBy, cx: &mut Context<Self>) {
        if self.sort_by == column {
            self.sort_reversed = !self.sort_reversed;
        } else {
            self.sort_by = column;
            self.sort_reversed = false;
        }
        self.filters_changed(cx);
    }

    pub fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom + 20., cx);
    }

    pub fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom - 20., cx);
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(60., 300.);
        if self.zoom != zoom {
            self.zoom = zoom;
            self.save_config();
            cx.notify();
        }
    }

    pub fn save_config(&self) {
        let show_hidden = self.show_hidden;
        let view_mode = match self.view_mode {
            ViewMode::Grid => "grid",
            ViewMode::List => "list",
        }
        .to_string();
        let sort_by = match self.sort_by {
            SortBy::Name => "name",
            SortBy::Size => "size",
            SortBy::Modified => "modified",
            SortBy::Type => "type",
        }
        .to_string();
        let sort_reversed = self.sort_reversed;
        let sort_folders_first = self.sort_folders_first;
        let type_filter = self.type_filter;
        let date_filter = self.date_filter;
        let size_filter = self.size_filter;
        let font_size = self.font_size;
        let zoom = self.zoom;
        let enable_thumbnails = self.enable_thumbnails;
        let show_col_permissions = self.show_col_permissions;
        let show_col_owner = self.show_col_owner;
        let show_col_ext = self.show_col_ext;
        let background_mode = self.background_mode.clone();
        let current_path = self.current_path.clone();
        let is_virtual = current_path == Path::new("recent:///");
        crate::config::Config::update(|config| {
            config.show_hidden = show_hidden;
            config.view_mode = view_mode.clone();
            config.sort_by = sort_by.clone();
            config.sort_reversed = sort_reversed;
            config.sort_folders_first = sort_folders_first;
            config.type_filter = type_filter;
            config.date_filter = date_filter;
            config.size_filter = size_filter;
            config.font_size = font_size;
            config.zoom = zoom;
            config.enable_thumbnails = enable_thumbnails;
            config.show_col_permissions = show_col_permissions;
            config.show_col_owner = show_col_owner;
            config.show_col_ext = show_col_ext;
            if !is_virtual {
                config.folder_views.insert(
                    current_path,
                    crate::config::FolderView {
                        view: view_mode,
                        sort: sort_by,
                        reversed: sort_reversed,
                        folders_first: sort_folders_first,
                        zoom,
                    },
                );
            }
            config.background_mode = background_mode;
            self.write_session(config);
        });
    }

    // --- Sub-renderers ---

    fn render_header(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> Div {
        let can_back = self.history.can_go_back();
        let can_forward = self.history.can_go_forward();
        let window_width = self.window_size.0 as f32;
        let right_cluster_est = if window_width >= 1250. {
            468.
        } else if window_width >= 1000. {
            320.
        } else {
            270.
        };
        let location_for_sidebar = |sidebar_visible: bool| {
            let header_left = if window_width >= 700. && sidebar_visible {
                theme::PANEL_MARGIN + theme::SIDEBAR_PANEL_WIDTH + theme::PANEL_GAP
            } else {
                theme::PANEL_MARGIN
            };
            let header_width = (window_width - header_left - theme::PANEL_MARGIN).max(200.);
            let center = window_width / 2. - header_left;
            let right_max = header_width - right_cluster_est - 18.;
            let half_avail = (center - 96.).min(right_max - center);
            (window_width >= 1000. && half_avail >= 110.).then(|| {
            let half_w = half_avail.min(190.);
                (center - half_w, half_w * 2.)
            })
        };
        let centered_location = location_for_sidebar(self.sidebar_visible);
        let collapsed_location = location_for_sidebar(false);
        let expanded_location = location_for_sidebar(true);
        let location_bar = if let (Some((closed_left, closed_width)), Some((open_left, open_width))) =
            (collapsed_location, expanded_location)
        {
            let target = if self.sidebar_visible { 1. } else { 0. };
            div()
                .with_spring(
                    "location-center-shape",
                    gpui::SpringAnimation::new(gpui::SpringConfig::new(260.0, 30.0, 0.92))
                        .to(target),
                    move |bar, progress| {
                        let progress = progress.clamp(0., 1.);
                        bar.absolute()
                            .left(px(closed_left + (open_left - closed_left) * progress))
                            .top(px((TITLE_BAR_HEIGHT - theme::BUTTON_HEIGHT) / 2.))
                            .w(px(closed_width + (open_width - closed_width) * progress))
                    },
                )
                .child(self.render_location_bar(theme, cx))
                .into_any_element()
        } else if let Some((left, width)) = centered_location {
            div()
                .absolute()
                .left(px(left))
                .top(px((TITLE_BAR_HEIGHT - theme::BUTTON_HEIGHT) / 2.))
                .w(px(width))
                .child(self.render_location_bar(theme, cx))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_w(px(80.))
                .max_w(px(380.))
                .child(self.render_location_bar(theme, cx))
                .into_any_element()
        };
        let divider = || div().w(px(1.)).h(px(14.)).bg(theme.button_border);

        div()
            .relative()
            .h(px(if window_width < 900. {
                88.
            } else {
                TITLE_BAR_HEIGHT
            }))
            .flex_shrink_0()
            .px_3()
            .flex()
            .when(window_width < 900., |d| d.flex_wrap())
            .items_center()
            .justify_between()
            .gap_2()
            // Left navigation cluster: Back / Forward in joint capsule + Folder title
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        icon_button(
                            "compact-locations",
                            "sidebar-left",
                            if window_width < 700. {
                                self.compact_sidebar
                            } else {
                                !self.sidebar_visible
                            },
                            true,
                            theme,
                        )
                        .size(px(theme::BUTTON_HEIGHT))
                        .bg(if (window_width < 700. && self.compact_sidebar)
                            || (window_width >= 700. && !self.sidebar_visible)
                        {
                            theme.sidebar_selected
                        } else {
                            theme.button_fill
                        })
                        .border_1()
                        .border_color(theme.button_border)
                        .shadow(theme::control_shadow(theme))
                        .aria_label(if (window_width < 700. && !self.compact_sidebar)
                            || (window_width >= 700. && !self.sidebar_visible)
                        {
                            "Show sidebar"
                        } else {
                            "Hide sidebar"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.window_size.0 < 700 {
                                this.compact_sidebar = !this.compact_sidebar;
                            } else {
                                this.sidebar_visible = !this.sidebar_visible;
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        theme::macos_capsule_container("nav-segment", theme)
                            .child(
                                theme::macos_joint_button(
                                    "nav-back",
                                    "chevron-left",
                                    false,
                                    can_back,
                                    theme,
                                )
                                .aria_label("Back")
                                .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                            )
                            .child(divider())
                            .child(
                                theme::macos_joint_button(
                                    "nav-forward",
                                    "chevron-right",
                                    false,
                                    can_forward,
                                    theme,
                                )
                                .aria_label("Forward")
                                .on_click(cx.listener(|this, _, _, cx| this.go_forward(cx))),
                            ),
                    ),
            )
            .child(location_bar)
            // Right controls cluster: Joint Capsules + Search Bar (matching macOS Finder in Image 2)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .when(window_width < 900., |d| d.w_full().justify_between())
                    .items_center()
                    .gap_2()
                    // 1. Segmented View Mode Switcher [ ⊞ | ≡ ] with sliding spring thumb
                    .child({
                        let active_view_idx = if self.view_mode == ViewMode::Grid {
                            0.
                        } else {
                            1.
                        };
                        let thumb_bg: Hsla = if theme.is_dark {
                            gpui::rgba(0xffffff28).into()
                        } else {
                            gpui::rgb(0xffffff).into()
                        };
                        let thumb_border: Hsla = if theme.is_dark {
                            gpui::rgba(0xffffff22).into()
                        } else {
                            gpui::rgba(0x00000014).into()
                        };
                        div()
                            .id("view-switcher-seg")
                            .relative()
                            .h(px(theme::BUTTON_HEIGHT))
                            .p(px(3.))
                            .rounded_full()
                            .bg(theme.button_fill)
                            .border_1()
                            .border_color(theme.button_border)
                            .shadow(theme::control_shadow(theme))
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .id("view-mode-pill")
                                    .absolute()
                                    .top(px(2.))
                                    .bottom(px(2.))
                                    .w(px(32.))
                                    .rounded_full()
                                    .bg(thumb_bg)
                                    .border_1()
                                    .border_color(thumb_border)
                                    .with_spring(
                                        "view-mode-pill",
                                        gpui::SpringAnimation::new(gpui::SpringConfig::new(
                                            460.0, 34.0, 0.65,
                                        ))
                                        .to(2. + active_view_idx * 32.),
                                        |pill, x| pill.left(px(x)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("view-grid")
                                    .role(Role::Button)
                                    .aria_label("Grid view")
                                    .relative()
                                    .w(px(32.))
                                    .h_full()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_view_mode(ViewMode::Grid, cx)
                                    }))
                                    .child(icon("grid", 15.).text_color(
                                        if self.view_mode == ViewMode::Grid {
                                            theme.text_primary
                                        } else {
                                            theme.text_muted
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("view-list")
                                    .role(Role::Button)
                                    .aria_label("List view")
                                    .relative()
                                    .w(px(32.))
                                    .h_full()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_view_mode(ViewMode::List, cx)
                                    }))
                                    .child(icon("list", 15.).text_color(
                                        if self.view_mode == ViewMode::List {
                                            theme.text_primary
                                        } else {
                                            theme.text_muted
                                        },
                                    )),
                            )
                    })
                    // 2. Joint action capsule: [ Copy path | Filter | More ]
                    .child(
                        theme::macos_joint_container("joint-actions-capsule", theme)
                            .child(
                                theme::macos_joint_button(
                                    "joint-btn-share",
                                    "copy",
                                    false,
                                    true,
                                    theme,
                                )
                                .aria_label("Copy path")
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let path_str = if let Some(e) =
                                            this.selected_index.and_then(|i| this.entry_at(i))
                                        {
                                            e.path.to_string_lossy().to_string()
                                        } else {
                                            this.current_path.to_string_lossy().to_string()
                                        };
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            path_str,
                                        ));
                                    },
                                )),
                            )
                            .child(divider())
                            .child(
                                theme::macos_joint_button(
                                    "joint-btn-filter",
                                    "filter",
                                    self.show_filter_menu || self.has_active_filters(),
                                    true,
                                    theme,
                                )
                                .aria_label("Filter files")
                                .relative()
                                .child(
                                    gpui::canvas(
                                        {
                                            let view = cx.weak_entity();
                                            move |bounds, _, cx| {
                                                if let Some(view) = view.upgrade() {
                                                    view.update(cx, |this, _| {
                                                        this.filter_bounds = Some(bounds)
                                                    });
                                                }
                                            }
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.show_filter_menu = !this.show_filter_menu;
                                        if this.show_filter_menu {
                                            this.popover_epoch = this.popover_epoch.wrapping_add(1);
                                        }
                                        this.show_more_menu = false;
                                        this.show_browser_tools = false;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(divider())
                            .child(
                                theme::macos_joint_button(
                                    "joint-btn-more",
                                    "more-horizontal",
                                    self.show_more_menu,
                                    true,
                                    theme,
                                )
                                .aria_label("More options")
                                .relative()
                                .child(
                                    gpui::canvas(
                                        {
                                            let view = cx.weak_entity();
                                            move |bounds, _, cx| {
                                                if let Some(view) = view.upgrade() {
                                                    view.update(cx, |this, _| {
                                                        this.more_bounds = Some(bounds)
                                                    });
                                                }
                                            }
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.show_more_menu = !this.show_more_menu;
                                        if this.show_more_menu {
                                            this.popover_epoch = this.popover_epoch.wrapping_add(1);
                                        }
                                        this.show_filter_menu = false;
                                        this.show_browser_tools = false;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        theme_button("browser-tools", ButtonLook::Secondary, theme)
                            .aria_label("Tools")
                            .relative()
                            .child(
                                gpui::canvas(
                                    {
                                        let view = cx.weak_entity();
                                        move |bounds, _, cx| {
                                            if let Some(view) = view.upgrade() {
                                                view.update(cx, |this, _| {
                                                    this.tools_bounds = Some(bounds)
                                                });
                                            }
                                        }
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                            .bg(if self.show_browser_tools {
                                theme.sidebar_selected
                            } else {
                                theme.button_fill
                            })
                            .border_color(theme.button_border)
                            .text_color(theme.text_primary)
                            .child(theme::icon("nav-tools", 15.).text_color(
                                if self.show_browser_tools {
                                    theme.text_primary
                                } else {
                                    theme.text_muted
                                },
                            ))
                            .when(window_width >= 1000., |d| d.child("Tools"))
                            .when(window_width >= 1000., |d| {
                                d.child(theme::icon("chevron-down-hi", 11.).text_color(
                                    if self.show_browser_tools {
                                        theme.text_primary
                                    } else {
                                        theme.text_muted
                                    },
                                ))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_browser_tools = !this.show_browser_tools;
                                if this.show_browser_tools {
                                    this.popover_epoch = this.popover_epoch.wrapping_add(1);
                                }
                                this.show_more_menu = false;
                                this.show_filter_menu = false;
                                cx.notify();
                            })),
                    )
                    // 3. macOS Finder-style search capsule
                    .child(
                        div()
                            .id("macos-search-bar")
                            .w(px(if window_width >= 1250. { 180. } else { 32. }))
                            .min_w(px(32.))
                            .flex_shrink_1()
                            .h(px(theme::BUTTON_HEIGHT))
                            .px(px(if window_width >= 1250. { 12. } else { 8. }))
                            .aria_label("Search files and folders")
                            .bg(theme.search_fill)
                            .rounded_full()
                            .border_1()
                            .border_color(theme.search_border)
                            .shadow(theme::control_shadow(theme))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .hover(|s| s.bg(theme.button_hover))
                            .active(|s| s.bg(theme.sidebar_selected))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_command_palette(None, cx);
                            }))
                            .child(theme::icon("search", 13.).text_color(theme.text_muted))
                            .when(window_width >= 1250., |search| {
                                search
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(theme::TEXT_SMALL))
                                            .text_color(theme.text_muted)
                                            .child(if self.search_query.is_empty() {
                                                "Search".to_string()
                                            } else {
                                                self.search_query.clone()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(if theme.is_dark {
                                                gpui::rgba(0xffffff12)
                                            } else {
                                                gpui::rgba(0x0000000c)
                                            })
                                            .text_size(px(10.))
                                            .text_color(theme.text_muted)
                                            .child("Ctrl+F"),
                                    )
                            }),
                    ),
            )
    }

    fn location_icon(path: &Path) -> &'static str {
        if path == Path::new("recent:///") {
            "clock"
        } else if path == Path::new("/") {
            "hard-drive"
        } else if dirs::data_local_dir().is_some_and(|d| path.starts_with(d.join("Trash/files"))) {
            "trash"
        } else if dirs::home_dir().as_deref() == Some(path) {
            "home"
        } else if dirs::download_dir().as_deref() == Some(path) {
            "download"
        } else if dirs::document_dir().as_deref() == Some(path) {
            "nav-documents"
        } else if dirs::desktop_dir().as_deref() == Some(path) {
            "nav-desktop"
        } else if dirs::picture_dir().as_deref() == Some(path) {
            "nav-pictures"
        } else if dirs::audio_dir().as_deref() == Some(path) {
            "nav-music"
        } else if dirs::video_dir().as_deref() == Some(path) {
            "nav-videos"
        } else {
            "folder-01"
        }
    }

    fn render_location_bar(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let loc_icon = Self::location_icon(&self.current_path);
        let view = cx.weak_entity();
        let measure = gpui::canvas(
            move |bounds, _, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, _| this.location_bounds = Some(bounds));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        if self.path_editing && self.rename_target.is_none() {
            return div()
                .relative()
                .child(measure)
                .h(px(theme::BUTTON_HEIGHT))
                .px_2p5()
                .bg(if theme.is_dark {
                    gpui::rgba(0x23252ef5)
                } else {
                    gpui::rgba(0xfffffff8)
                })
                .border_1()
                .border_color(theme.surface_border)
                .rounded_full()
                .shadow(theme::control_shadow(theme))
                .flex()
                .items_center()
                .gap_2()
                .child(theme::icon(loc_icon, 14.).text_color(theme.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(self.path_field.render_contents(
                            "Enter a folder path…",
                            self.font_size.max(14.),
                            theme,
                        )),
                )
                .child(
                    div()
                        .id("path-commit-btn")
                        .role(Role::Button)
                        .cursor_pointer()
                        .p_1()
                        .rounded_full()
                        .hover(|s| s.bg(theme.button_hover))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.commit_path_input(window, cx)),
                        )
                        .child(theme::icon("check-hi", 13.).text_color(theme.accent)),
                )
                .child(
                    div()
                        .id("path-cancel-btn")
                        .role(Role::Button)
                        .cursor_pointer()
                        .p_1()
                        .rounded_full()
                        .hover(|s| s.bg(theme.button_hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.path_editing = false;
                            this.rename_target = None;
                            cx.notify();
                        }))
                        .child(theme::icon("cancel-01", 13.).text_color(theme.text_muted)),
                )
                .into_any_element();
        }

        // Clickable breadcrumb segments inside the centered rounded location pill.
        let visible_crumbs: Vec<(String, PathBuf)> = if self.current_path == Path::new("recent:///")
        {
            vec![("Recents".to_string(), PathBuf::from("recent:///"))]
        } else {
            let mut crumbs: Vec<(String, PathBuf)> = Vec::new();
            let mut cur = Some(self.current_path.as_path());
            while let Some(p) = cur {
                let label = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "/".to_string());
                crumbs.push((label, p.to_path_buf()));
                cur = p.parent();
            }
            crumbs.reverse();
            let keep_start = crumbs.len().saturating_sub(5);
            crumbs.into_iter().skip(keep_start).collect()
        };
        let last_idx = visible_crumbs.len().saturating_sub(1);
        let root_first = visible_crumbs
            .first()
            .is_some_and(|(label, _)| label == "/");

        Self::folder_drop_target(
            div().id("location-pill").relative().child(measure),
            self.current_path.clone(),
            *theme,
            cx,
        )
        .role(Role::Button)
        .aria_label("Edit location")
        .h(px(theme::BUTTON_HEIGHT))
        .px_3()
        .rounded_full()
        .bg(theme.button_fill)
        .border_1()
        .border_color(theme.button_border)
        .shadow(theme::control_shadow(theme))
        .flex()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .hover(|style| style.bg(theme.button_hover))
        .active(|style| style.bg(theme.sidebar_selected))
        .on_click(cx.listener(|this, _, _, cx| {
            this.path_editing = true;
            this.path_select_all = false;
            this.rename_target = None;
            let text = this.current_path.to_string_lossy().into_owned();
            this.path_input_text = text.clone();
            this.path_field.set_text(text);
            this.request_completions(cx);
            cx.notify();
        }))
        .child(icon(loc_icon, 14.).flex_shrink_0().text_color(theme.accent))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .gap_0p5()
                .children(visible_crumbs.into_iter().enumerate().flat_map(
                    |(i, (label, target))| {
                        let mut parts = Vec::new();
                        if i > 0 && !(i == 1 && root_first) {
                            parts.push(
                                div()
                                    .px_0p5()
                                    .text_size(px(13.))
                                    .text_color(theme.text_muted.opacity(0.65))
                                    .child("›")
                                    .into_any_element(),
                            );
                        }
                        let is_last = i == last_idx;
                        parts.push(
                            div()
                                .id(("crumb", i))
                                .px_1()
                                .py_0p5()
                                .rounded(px(5.))
                                .text_size(px(if is_last { 13. } else { 12.5 }))
                                .text_color(if is_last {
                                    theme.text_primary
                                } else {
                                    theme.text_muted
                                })
                                .font_weight(if is_last {
                                    gpui::FontWeight::MEDIUM
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .hover(|s| s.bg(theme.sidebar_selected).text_color(theme.text_primary))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.navigate_to(target.clone(), cx);
                                }))
                                .child(label)
                                .into_any_element(),
                        );
                        parts
                    },
                )),
        )
        .child(
            icon("pencil", 13.)
                .flex_shrink_0()
                .text_color(theme.text_muted),
        )
        .into_any_element()
    }

    fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if self.update.busy() || matches!(self.update, Update::Installed(_)) {
            return;
        }

        self.update = Update::Checking;
        cx.notify();
        let (tx, rx) = async_channel::unbounded();
        cx.background_executor()
            .spawn(async move {
                let result = updater::run(|progress| {
                    let _ = tx.send_blocking(progress);
                });
                let status = result
                    .unwrap_or_else(|error| Update::Failed(format!("Update failed: {error}")));
                let _ = tx.send_blocking(status);
            })
            .detach();
        cx.spawn(async move |view, cx| {
            while let Ok(status) = rx.recv().await {
                if view
                    .update(cx, |this, cx| {
                        this.update = status;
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

    fn render_update_settings(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> Div {
        let available = updater::available();
        let can_check =
            available && !self.update.busy() && !matches!(self.update, Update::Installed(_));
        let detail = if !available {
            "Automatic updates require the Linux x86-64 AppImage".to_string()
        } else if matches!(self.update, Update::Idle) {
            "New releases download and install automatically after a check".to_string()
        } else {
            self.update.status()
        };
        div()
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(theme.surface_border)
            .bg(theme.card)
            .flex()
            .gap_3()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(format!("Shark v{}", updater::VERSION)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.text_muted)
                            .child(detail),
                    ),
            )
            .when(can_check, |row| {
                row.child(
                    theme_button("check-for-updates", ButtonLook::Secondary, theme)
                        .flex_shrink_0()
                        .child("Check for Updates")
                        .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(cx))),
                )
            })
    }

    fn render_settings_modal(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let modal_w = (self.window_size.0 as f32 - 48.).clamp(340., 740.);
        let modal_h = (self.window_size.1 as f32 - 64.).clamp(320., 500.);
        let epoch = self.popover_epoch;
        let page = self.settings_page;
        let categories: [(usize, &str, &str, &str); 5] = [
            (
                0,
                "Appearance",
                "palette",
                "Theme, glass material, and interface sizing",
            ),
            (
                1,
                "Browsing",
                "sliders",
                "Visibility, sorting, previews, and list columns",
            ),
            (2, "Accessibility", "eye", "Motion and contrast preferences"),
            (3, "Updates", "rotate-cw", "Check for new Shark releases"),
            (4, "Shortcuts", "keyboard", "Customize keyboard bindings"),
        ];
        let (_, page_title, _, page_subtitle) = categories
            .iter()
            .copied()
            .find(|(idx, _, _, _)| *idx == page)
            .unwrap_or(categories[0]);

        let divider = || {
            div().h(px(1.)).mx_4().bg(if theme.is_dark {
                gpui::rgba(0xffffff12)
            } else {
                gpui::rgba(0x00000010)
            })
        };
        let card = || {
            div()
                .rounded(px(12.))
                .bg(theme.card)
                .border_1()
                .border_color(theme.surface_border)
                .overflow_hidden()
        };
        let section_heading = |label: &'static str| {
            div()
                .px_1()
                .pb_1p5()
                .text_size(px(11.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text_muted)
                .child(label)
        };
        let sidebar_bg: Hsla = if theme.is_dark {
            gpui::rgba(0x16181eff).into()
        } else {
            gpui::rgba(0xebedf2ff).into()
        };
        let content_bg: Hsla = if theme.is_dark {
            gpui::rgb(0x202229).into()
        } else {
            gpui::rgb(0xf7f8fa).into()
        };
        let track_bg: Hsla = if theme.is_dark {
            gpui::rgba(0x00000038).into()
        } else {
            gpui::rgba(0x0000000a).into()
        };
        let thumb_bg: Hsla = if theme.is_dark {
            gpui::rgba(0xffffff24).into()
        } else {
            gpui::rgb(0xffffff).into()
        };
        let track_w = 210.;
        let sliding_control = |track_id: &'static str,
                               pill_id: &'static str,
                               count: usize,
                               active_idx: usize,
                               children: Vec<AnyElement>| {
            let inner = track_w - 6.;
            let seg_w = inner / count as f32;
            div()
                .id(track_id)
                .relative()
                .w(px(track_w))
                .h(px(30.))
                .p(px(3.))
                .rounded(px(8.))
                .bg(track_bg)
                .flex_shrink_0()
                .flex()
                .items_center()
                .child(
                    div()
                        .id(pill_id)
                        .absolute()
                        .top(px(2.))
                        .bottom(px(2.))
                        .w(px(seg_w))
                        .rounded(px(6.))
                        .bg(thumb_bg)
                        .shadow(theme::control_shadow(theme))
                        .with_spring(
                            pill_id,
                            gpui::SpringAnimation::new(gpui::SpringConfig::new(420.0, 34.0, 0.65))
                                .to(3. + active_idx as f32 * seg_w),
                            |pill, x| pill.left(px(x)),
                        ),
                )
                .children(children)
        };
        let seg_item = |id: &'static str, active: bool, label: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .relative()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if active {
                    theme.text_primary
                } else {
                    theme.text_muted
                })
                .when(!active, |d| d.hover(|s| s.text_color(theme.text_primary)))
                .child(label)
        };

        let theme_idx = match self.theme_mode {
            theme::ThemeMode::System => 0,
            theme::ThemeMode::Light => 1,
            theme::ThemeMode::Dark => 2,
        };
        let material_idx = if self.background_mode == "solid" {
            1
        } else {
            0
        };
        let zoom_idx = if self.zoom <= 95. {
            0
        } else if self.zoom <= 140. {
            1
        } else if self.zoom <= 200. {
            2
        } else {
            3
        };
        let font_idx = if (self.font_size - 12.).abs() < 0.5 {
            0
        } else if (self.font_size - 14.).abs() < 0.5 {
            1
        } else if (self.font_size - 15.).abs() < 0.5 {
            2
        } else {
            3
        };

        div()
            .id("settings-modal-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(self.comfort.panel_focus.as_ref().unwrap())
            .tab_group()
            .bg(gpui::rgba(0x00000066))
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_settings_modal = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("settings-modal-content")
                    .relative()
                    .w(px(modal_w))
                    .h(px(modal_h))
                    .max_w_full()
                    .max_h_full()
                    .bg(content_bg)
                    .border_1()
                    .border_color(theme.surface_border)
                    .rounded(px(20.))
                    .shadow(theme::floating_panel_shadows(theme))
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .with_animation(
                        ("settings-modal-enter", epoch),
                        crate::ui::spring::SPRING_SILKY.into_animation(280),
                        |modal, progress| {
                            modal
                                .top(px(14. * (1. - progress)))
                                .opacity(progress.clamp(0., 1.))
                        },
                    )
                    // Left category rail with sliding spring highlight
                    .child(
                        div()
                            .w(px(if modal_w < 560. { 148. } else { 196. }))
                            .h_full()
                            .flex_shrink_0()
                            .bg(sidebar_bg)
                            .border_r_1()
                            .border_color(theme.surface_border)
                            .p_3()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .px_2p5()
                                    .pt_1()
                                    .pb_3()
                                    .text_size(px(16.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("Settings"),
                            )
                            .child(
                                div()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id("settings-rail-pill")
                                            .absolute()
                                            .left_0()
                                            .right_0()
                                            .h(px(34.))
                                            .rounded(px(8.))
                                            .bg(theme.sidebar_selected)
                                            .with_spring(
                                                "settings-rail-pill",
                                                gpui::SpringAnimation::new(gpui::SpringConfig::new(420.0, 34.0, 0.65))
                                                    .to(page as f32 * 38.),
                                                |pill, y| pill.top(px(y)),
                                            ),
                                    )
                                    .children(categories.into_iter().map(|(index, label, glyph, _)| {
                                        let active = page == index;
                                        div()
                                            .id(("settings-section", index))
                                            .role(Role::Button)
                                            .relative()
                                            .h(px(34.))
                                            .px_2p5()
                                            .rounded(px(8.))
                                            .flex()
                                            .items_center()
                                            .gap_2p5()
                                            .cursor_pointer()
                                            .when(!active, |row| row.hover(|s| s.bg(theme.sidebar_hover)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.settings_page = index;
                                                this.comfort.capture = None;
                                                this.comfort.error = None;
                                                this.settings_scroll.set_offset(gpui::point(px(0.), px(0.)));
                                                cx.notify();
                                            }))
                                            .child(
                                                icon(glyph, 15.).text_color(if active {
                                                    theme.accent
                                                } else {
                                                    theme.text_muted
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(13.))
                                                    .font_weight(if active {
                                                        gpui::FontWeight::SEMIBOLD
                                                    } else {
                                                        gpui::FontWeight::NORMAL
                                                    })
                                                    .text_color(if active {
                                                        theme.text_primary
                                                    } else {
                                                        theme.text_muted
                                                    })
                                                    .child(label),
                                            )
                                    })),
                            ),
                    )
                    // Right content pane
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_6()
                                    .pt_5()
                                    .pb_4()
                                    .flex()
                                    .items_start()
                                    .justify_between()
                                    .gap_3()
                                    .border_b_1()
                                    .border_color(theme.surface_border)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_size(px(18.))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_primary)
                                                    .child(page_title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(theme.text_muted)
                                                    .child(page_subtitle),
                                            ),
                                    )
                                    .child(
                                        icon_button("close-settings", "cancel-01", false, true, theme)
                                            .aria_label("Close settings")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.show_settings_modal = false;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .id("settings-scroll")
                                    .track_scroll(&self.settings_scroll)
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .px_6()
                                    .py_5()
                                    .flex()
                                    .flex_col()
                                    .gap_4()
                                    .with_animation(
                                        ("settings-page-fade", page),
                                        crate::ui::spring::SPRING_SILKY.into_animation(200),
                                        |pane, progress| pane.opacity(progress.clamp(0., 1.)),
                                    )
                                    .when(page == 0, |body| {
                                        body.child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_1p5()
                                                .child(section_heading("Look & Material"))
                                                .child(
                                                    card()
                                                        .child(theme::settings_row(
                                                            "Theme",
                                                            "Follow the system or choose light or dark",
                                                            sliding_control("settings-theme-track", "settings-theme-pill", 3, theme_idx, vec![
                                                                seg_item("theme-system", self.theme_mode == theme::ThemeMode::System, "System").on_click(cx.listener(|this, _, _, cx| this.set_theme_mode(theme::ThemeMode::System, cx))).into_any_element(),
                                                                seg_item("theme-light", self.theme_mode == theme::ThemeMode::Light, "Light").on_click(cx.listener(|this, _, _, cx| this.set_theme_mode(theme::ThemeMode::Light, cx))).into_any_element(),
                                                                seg_item("theme-dark", self.theme_mode == theme::ThemeMode::Dark, "Dark").on_click(cx.listener(|this, _, _, cx| this.set_theme_mode(theme::ThemeMode::Dark, cx))).into_any_element(),
                                                            ]).into_any_element(),
                                                            theme,
                                                        ))
                                                        .child(divider())
                                                        .child(theme::settings_row(
                                                            "Window material",
                                                            "Translucent frosted glass or solid surface",
                                                            sliding_control("settings-bg-track", "settings-bg-pill", 2, material_idx, vec![
                                                                seg_item("bg-frosted", self.background_mode != "solid", "Frosted").on_click(cx.listener(|this, _, _, cx| {
                                                                    this.background_mode = "frosted".to_string();
                                                                    if let Some(coord) = &mut this.blur_coordinator {
                                                                        coord.set_enabled(true);
                                                                    }
                                                                    this.save_config();
                                                                    cx.notify();
                                                                })).into_any_element(),
                                                                seg_item("bg-solid", self.background_mode == "solid", "Solid").on_click(cx.listener(|this, _, _, cx| {
                                                                    this.background_mode = "solid".to_string();
                                                                    if let Some(coord) = &mut this.blur_coordinator {
                                                                        coord.set_enabled(false);
                                                                    }
                                                                    this.save_config();
                                                                    cx.notify();
                                                                })).into_any_element(),
                                                            ]).into_any_element(),
                                                            theme,
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_1p5()
                                                .child(section_heading("Scale & Density"))
                                                .child(
                                                    card()
                                                        .child(theme::settings_row(
                                                            "Icon size",
                                                            "Thumbnail scale in grid view",
                                                            sliding_control("settings-zoom-track", "settings-zoom-pill", 4, zoom_idx, vec![
                                                                seg_item("zoom-sm", zoom_idx == 0, "S").on_click(cx.listener(|this, _, _, cx| this.set_zoom(80., cx))).into_any_element(),
                                                                seg_item("zoom-med", zoom_idx == 1, "M").on_click(cx.listener(|this, _, _, cx| this.set_zoom(120., cx))).into_any_element(),
                                                                seg_item("zoom-lg", zoom_idx == 2, "L").on_click(cx.listener(|this, _, _, cx| this.set_zoom(180., cx))).into_any_element(),
                                                                seg_item("zoom-xl", zoom_idx == 3, "XL").on_click(cx.listener(|this, _, _, cx| this.set_zoom(250., cx))).into_any_element(),
                                                            ]).into_any_element(),
                                                            theme,
                                                        ))
                                                        .child(divider())
                                                        .child(theme::settings_row(
                                                            "Text size",
                                                            "Interface font size in pixels",
                                                            sliding_control("settings-font-track", "settings-font-pill", 4, font_idx, vec![
                                                                seg_item("font-sm", font_idx == 0, "12").on_click(cx.listener(|this, _, _, cx| { this.font_size = 12.; this.save_config(); cx.notify(); })).into_any_element(),
                                                                seg_item("font-def", font_idx == 1, "14").on_click(cx.listener(|this, _, _, cx| { this.font_size = 14.; this.save_config(); cx.notify(); })).into_any_element(),
                                                                seg_item("font-med", font_idx == 2, "15").on_click(cx.listener(|this, _, _, cx| { this.font_size = 15.; this.save_config(); cx.notify(); })).into_any_element(),
                                                                seg_item("font-lg", font_idx == 3, "16").on_click(cx.listener(|this, _, _, cx| { this.font_size = 16.; this.save_config(); cx.notify(); })).into_any_element(),
                                                            ]).into_any_element(),
                                                            theme,
                                                        )),
                                                ),
                                        )
                                    })
                                    .when(page == 1, |body| {
                                        body.child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_1p5()
                                                .child(section_heading("Files & Previews"))
                                                .child(
                                                    card()
                                                        .child(theme::settings_row(
                                                            "Hidden files",
                                                            "Show files beginning with a dot",
                                                            theme::toggle_switch("toggle-hidden-btn", "Show hidden files", self.show_hidden, theme)
                                                                .on_click(cx.listener(|this, _, _, cx| this.toggle_hidden(cx)))
                                                                .into_any_element(),
                                                            theme,
                                                        ))
                                                        .child(divider())
                                                        .child(theme::settings_row(
                                                            "Folders first",
                                                            "Keep folders grouped above files",
                                                            theme::toggle_switch("toggle-folders-first-btn", "Sort folders first", self.sort_folders_first, theme)
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.sort_folders_first = !this.sort_folders_first;
                                                                    this.sort_and_filter();
                                                                    this.save_config();
                                                                    cx.notify();
                                                                }))
                                                                .into_any_element(),
                                                            theme,
                                                        ))
                                                        .child(divider())
                                                        .child(theme::settings_row(
                                                            "Thumbnail previews",
                                                            "Generate previews for images and videos",
                                                            theme::toggle_switch("toggle-thumbs-btn", "Thumbnail previews", self.enable_thumbnails, theme)
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.enable_thumbnails = !this.enable_thumbnails;
                                                                    this.save_config();
                                                                    cx.notify();
                                                                }))
                                                                .into_any_element(),
                                                            theme,
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_1p5()
                                                .child(section_heading("List Columns"))
                                                .child(
                                                    card()
                                                        .child(theme::settings_row(
                                                            "Extension",
                                                            "Show file extensions in list view",
                                                            theme::toggle_switch("toggle-col-ext", "Extension column", self.show_col_ext, theme)
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.show_col_ext = !this.show_col_ext;
                                                                    this.save_config();
                                                                    cx.notify();
                                                                }))
                                                                .into_any_element(),
                                                            theme,
                                                        ))
                                                        .child(divider())
                                                        .child(theme::settings_row(
                                                            "Permissions",
                                                            "Show POSIX permissions in list view",
                                                            theme::toggle_switch("toggle-col-perms", "Permissions column", self.show_col_permissions, theme)
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.show_col_permissions = !this.show_col_permissions;
                                                                    this.save_config();
                                                                    cx.notify();
                                                                }))
                                                                .into_any_element(),
                                                            theme,
                                                        ))
                                                        .child(divider())
                                                        .child(theme::settings_row(
                                                            "Owner",
                                                            "Show owner column in list view",
                                                            theme::toggle_switch("toggle-col-owner", "Owner column", self.show_col_owner, theme)
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.show_col_owner = !this.show_col_owner;
                                                                    this.save_config();
                                                                    cx.notify();
                                                                }))
                                                                .into_any_element(),
                                                            theme,
                                                        )),
                                                ),
                                        )
                                        .child(
                                            card()
                                                .child(theme::settings_row(
                                                    "Default file manager",
                                                    "Open folders with Shark across your desktop",
                                                    theme::toggle_switch(
                                                        "toggle-default-fm",
                                                        "Use Shark as default file manager",
                                                        crate::platform::is_default_file_manager(),
                                                        theme,
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        let enable = !crate::platform::is_default_file_manager();
                                                        let prev = crate::config::Config::load()
                                                            .previous_file_manager;
                                                        match crate::platform::set_default_file_manager(
                                                            enable,
                                                            prev.as_deref(),
                                                        ) {
                                                            Ok(saved_prev) => {
                                                                crate::config::Config::update(|c| {
                                                                    c.previous_file_manager = saved_prev;
                                                                });
                                                                this.status_message = Some(if enable {
                                                                    "Shark is now your default file manager".into()
                                                                } else {
                                                                    "Restored previous default file manager".into()
                                                                });
                                                            }
                                                            Err(err) => {
                                                                this.status_message = Some(err);
                                                            }
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .into_any_element(),
                                                    theme,
                                                ))
                                                .child(divider())
                                                .child(theme::settings_row(
                                                    "External terminal",
                                                    "Open a shell in the current folder",
                                                    theme_button("settings-open-term", ButtonLook::Secondary, theme)
                                                        .h(px(30.))
                                                        .rounded(px(7.))
                                                        .on_click(cx.listener(|this, _, _, cx| this.open_terminal_with_status(&this.current_path.clone(), cx)))
                                                        .child("Open Terminal")
                                                        .into_any_element(),
                                                    theme,
                                                )),
                                        )
                                    })
                                    .when(page == 2, |body| {
                                        body.child(self.render_comfort_settings(theme, cx))
                                    })
                                    .when(page == 3, |body| {
                                        body.child(self.render_update_settings(theme, cx))
                                    })
                                    .when(page == 4, |body| {
                                        body.child(self.render_shortcut_settings(theme, cx))
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_filter_popover(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_any_filter_active = self.has_active_filters();
        let total_count = self
            .entries
            .iter()
            .filter(|e| self.show_hidden || !e.is_hidden)
            .count();
        let filtered_count = self.filtered_indices.len();
        let popover_w = 296.;
        let track_inner_w = 266.;
        let win_w = self.window_size.0 as f32;
        let left = self
            .filter_bounds
            .map(|b| f32::from(b.left()) + f32::from(b.size.width) / 2. - popover_w / 2.)
            .unwrap_or(win_w - popover_w - 200.)
            .clamp(12., (win_w - popover_w - 12.).max(12.));
        let top = self
            .filter_bounds
            .map(|b| f32::from(b.bottom()) + 8.)
            .unwrap_or(52.);
        let epoch = self.popover_epoch;

        let card_bg: Hsla = if theme.is_dark {
            gpui::rgba(0x1c1f26f7).into()
        } else {
            gpui::rgba(0xfafbfcf8).into()
        };
        let rule_color: Hsla = if theme.is_dark {
            gpui::rgba(0xffffff14).into()
        } else {
            gpui::rgba(0x00000010).into()
        };
        let track_bg: Hsla = if theme.is_dark {
            gpui::rgba(0x00000038).into()
        } else {
            gpui::rgba(0x0000000b).into()
        };
        let thumb_bg: Hsla = if theme.is_dark {
            gpui::rgba(0xffffff24).into()
        } else {
            gpui::rgb(0xffffff).into()
        };
        let thumb_border: Hsla = if theme.is_dark {
            gpui::rgba(0xffffff1f).into()
        } else {
            gpui::rgba(0x00000014).into()
        };

        let sort_idx = match self.sort_by {
            SortBy::Name => 0,
            SortBy::Modified => 1,
            SortBy::Size => 2,
            SortBy::Type => 3,
        };
        let date_idx = match self.date_filter {
            DateFilter::Any => 0,
            DateFilter::Today => 1,
            DateFilter::Last7Days => 2,
            DateFilter::Last30Days | DateFilter::ThisYear => 3,
        };
        let size_idx = match self.size_filter {
            SizeFilter::Any => 0,
            SizeFilter::Small => 1,
            SizeFilter::Medium => 2,
            SizeFilter::Large => 3,
        };
        let seg_w = track_inner_w / 4.;
        let sliding_track = |track_id: &'static str,
                             pill_id: &'static str,
                             active_idx: usize,
                             children: Vec<AnyElement>| {
            div()
                .id(track_id)
                .relative()
                .w(px(track_inner_w + 6.))
                .h(px(30.))
                .p(px(3.))
                .rounded(px(9.))
                .bg(track_bg)
                .border_1()
                .border_color(rule_color)
                .flex()
                .items_center()
                .child(
                    div()
                        .id(pill_id)
                        .absolute()
                        .top(px(2.))
                        .bottom(px(2.))
                        .w(px(seg_w))
                        .rounded(px(6.5))
                        .bg(thumb_bg)
                        .border_1()
                        .border_color(thumb_border)
                        .shadow(theme::control_shadow(theme))
                        .with_spring(
                            pill_id,
                            gpui::SpringAnimation::new(gpui::SpringConfig::new(420.0, 34.0, 0.65))
                                .to(3. + active_idx as f32 * seg_w),
                            |pill, x| pill.left(px(x)),
                        ),
                )
                .children(children)
        };
        let seg_label = |id: &'static str, active: bool, label: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .relative()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(11.5))
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if active {
                    theme.text_primary
                } else {
                    theme.text_muted
                })
                .when(!active, |d| d.hover(|s| s.text_color(theme.text_primary)))
                .child(label)
        };
        let type_row =
            |id: &'static str, active: bool, glyph: &'static str, label: &'static str| {
                div()
                    .id(id)
                    .role(Role::Button)
                    .h(px(28.))
                    .px_2()
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .cursor_pointer()
                    .when(active, |d| d.bg(theme.sidebar_selected))
                    .when(!active, |d| d.hover(|s| s.bg(theme.card_hover)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(icon(glyph, 13.).text_color(if active {
                                theme.accent
                            } else {
                                theme.text_muted
                            }))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .font_weight(if active {
                                        gpui::FontWeight::MEDIUM
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .text_color(if active {
                                        theme.accent
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(label),
                            ),
                    )
                    .when(active, |d| {
                        d.child(icon("check-hi", 11.).text_color(theme.accent))
                    })
            };
        let section_label = |label: &'static str| {
            div()
                .text_size(px(10.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text_muted)
                .child(label)
        };
        let count_text = if filtered_count == total_count {
            format!("{total_count}")
        } else {
            format!("{filtered_count}/{total_count}")
        };

        div()
            .id("filter-popover-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x00000000))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_filter_menu = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("filter-popover-card")
                    .absolute()
                    .left(px(left))
                    .w(px(popover_w))
                    .bg(card_bg)
                    .border_1()
                    .border_color(theme.surface_border)
                    .shadow(theme::popover_shadows(theme))
                    .rounded(px(14.))
                    .overflow_hidden()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .with_animation(
                        ("filter-popover-enter", epoch),
                        crate::ui::spring::SPRING_SILKY.into_animation(240),
                        move |card, progress| {
                            let y = top - 8. * (1. - progress);
                            card.top(px(y)).opacity(progress.clamp(0., 1.))
                        },
                    )
                    // Header
                    .child(
                        div()
                            .px_0p5()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(icon("filter", 13.).text_color(theme.accent))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child("Sort & Filter"),
                                    ),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(track_bg)
                                    .text_size(px(10.5))
                                    .text_color(theme.text_muted)
                                    .child(count_text),
                            ),
                    )
                    // Sort section with inline direction button + sliding pill
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .px_0p5()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(section_label("SORT"))
                                    .child(
                                        div()
                                            .id("sort-dir-toggle")
                                            .role(Role::Button)
                                            .h(px(24.))
                                            .px_2()
                                            .rounded(px(6.))
                                            .bg(theme.button_fill)
                                            .border_1()
                                            .border_color(theme.button_border)
                                            .shadow(theme::control_shadow(theme))
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .text_color(theme.text_primary)
                                            .hover(|s| {
                                                s.bg(theme.button_hover)
                                                    .text_color(theme.text_primary)
                                            })
                                            .active(|s| s.bg(theme.sidebar_selected))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.sort_reversed = !this.sort_reversed;
                                                this.filters_changed(cx);
                                            }))
                                            .child(
                                                icon(
                                                    if self.sort_reversed {
                                                        "nav-arrow-down"
                                                    } else {
                                                        "nav-arrow-up"
                                                    },
                                                    11.,
                                                )
                                                .text_color(theme.text_muted),
                                            )
                                            .child(if self.sort_reversed { "Desc" } else { "Asc" }),
                                    ),
                            )
                            .child(sliding_track(
                                "sort-seg-track",
                                "sort-seg-pill",
                                sort_idx,
                                vec![
                                    seg_label("sort-name", self.sort_by == SortBy::Name, "Name")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if this.sort_by != SortBy::Name {
                                                this.sort_by = SortBy::Name;
                                                this.filters_changed(cx);
                                            }
                                        }))
                                        .into_any_element(),
                                    seg_label(
                                        "sort-date",
                                        self.sort_by == SortBy::Modified,
                                        "Date",
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.sort_by != SortBy::Modified {
                                            this.sort_by = SortBy::Modified;
                                            this.filters_changed(cx);
                                        }
                                    }))
                                    .into_any_element(),
                                    seg_label("sort-size", self.sort_by == SortBy::Size, "Size")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if this.sort_by != SortBy::Size {
                                                this.sort_by = SortBy::Size;
                                                this.filters_changed(cx);
                                            }
                                        }))
                                        .into_any_element(),
                                    seg_label("sort-type", self.sort_by == SortBy::Type, "Type")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if this.sort_by != SortBy::Type {
                                                this.sort_by = SortBy::Type;
                                                this.filters_changed(cx);
                                            }
                                        }))
                                        .into_any_element(),
                                ],
                            )),
                    )
                    .child(div().h(px(1.)).bg(rule_color))
                    // File type 2-column menu grid
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().px_0p5().child(section_label("TYPE")))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .child(
                                        type_row(
                                            "f-type-all",
                                            self.type_filter == TypeFilter::All,
                                            "layers",
                                            "All items",
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.type_filter = TypeFilter::All;
                                                this.filters_changed(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(2.))
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    type_row(
                                                        "f-type-folders",
                                                        self.type_filter == TypeFilter::Folders,
                                                        "folder-01",
                                                        "Folders",
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.type_filter = TypeFilter::Folders;
                                                        this.filters_changed(cx);
                                                    })),
                                                ),
                                            )
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    type_row(
                                                        "f-type-docs",
                                                        self.type_filter == TypeFilter::Documents,
                                                        "nav-documents",
                                                        "Docs",
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.type_filter = TypeFilter::Documents;
                                                        this.filters_changed(cx);
                                                    })),
                                                ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(2.))
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    type_row(
                                                        "f-type-images",
                                                        self.type_filter == TypeFilter::Images,
                                                        "nav-pictures",
                                                        "Images",
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.type_filter = TypeFilter::Images;
                                                        this.filters_changed(cx);
                                                    })),
                                                ),
                                            )
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    type_row(
                                                        "f-type-media",
                                                        self.type_filter == TypeFilter::Media,
                                                        "nav-videos",
                                                        "Media",
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.type_filter = TypeFilter::Media;
                                                        this.filters_changed(cx);
                                                    })),
                                                ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(2.))
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    type_row(
                                                        "f-type-code",
                                                        self.type_filter == TypeFilter::Code,
                                                        "nav-code",
                                                        "Code",
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.type_filter = TypeFilter::Code;
                                                        this.filters_changed(cx);
                                                    })),
                                                ),
                                            )
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    type_row(
                                                        "f-type-archives",
                                                        self.type_filter == TypeFilter::Archives,
                                                        "nav-archive",
                                                        "Archives",
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.type_filter = TypeFilter::Archives;
                                                        this.filters_changed(cx);
                                                    })),
                                                ),
                                            ),
                                    ),
                            ),
                    )
                    .child(div().h(px(1.)).bg(rule_color))
                    // Date modified with sliding spring pill
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(div().px_0p5().child(section_label("MODIFIED")))
                            .child(sliding_track(
                                "date-seg-track",
                                "date-seg-pill",
                                date_idx,
                                vec![
                                    seg_label(
                                        "f-date-any",
                                        self.date_filter == DateFilter::Any,
                                        "Any",
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.date_filter = DateFilter::Any;
                                        this.filters_changed(cx);
                                    }))
                                    .into_any_element(),
                                    seg_label(
                                        "f-date-today",
                                        self.date_filter == DateFilter::Today,
                                        "Today",
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.date_filter = DateFilter::Today;
                                        this.filters_changed(cx);
                                    }))
                                    .into_any_element(),
                                    seg_label(
                                        "f-date-7d",
                                        self.date_filter == DateFilter::Last7Days,
                                        "7 days",
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.date_filter = DateFilter::Last7Days;
                                        this.filters_changed(cx);
                                    }))
                                    .into_any_element(),
                                    seg_label(
                                        "f-date-30d",
                                        matches!(
                                            self.date_filter,
                                            DateFilter::Last30Days | DateFilter::ThisYear
                                        ),
                                        "30 days",
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.date_filter = DateFilter::Last30Days;
                                        this.filters_changed(cx);
                                    }))
                                    .into_any_element(),
                                ],
                            )),
                    )
                    // File size with sliding spring pill
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(div().px_0p5().child(section_label("SIZE")))
                            .child(sliding_track(
                                "size-seg-track",
                                "size-seg-pill",
                                size_idx,
                                vec![
                                    seg_label(
                                        "f-size-any",
                                        self.size_filter == SizeFilter::Any,
                                        "Any",
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.size_filter = SizeFilter::Any;
                                        this.filters_changed(cx);
                                    }))
                                    .into_any_element(),
                                    seg_label(
                                        "f-size-small",
                                        self.size_filter == SizeFilter::Small,
                                        "< 1M",
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.size_filter = SizeFilter::Small;
                                        this.filters_changed(cx);
                                    }))
                                    .into_any_element(),
                                    seg_label(
                                        "f-size-med",
                                        self.size_filter == SizeFilter::Medium,
                                        "1–100M",
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.size_filter = SizeFilter::Medium;
                                        this.filters_changed(cx);
                                    }))
                                    .into_any_element(),
                                    seg_label(
                                        "f-size-large",
                                        self.size_filter == SizeFilter::Large,
                                        "> 100M",
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.size_filter = SizeFilter::Large;
                                        this.filters_changed(cx);
                                    }))
                                    .into_any_element(),
                                ],
                            )),
                    )
                    // Conditional footer only when filters are active
                    .when(is_any_filter_active, |col| {
                        col.child(
                            div()
                                .pt_1p5()
                                .border_t_1()
                                .border_color(rule_color)
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .id("f-reset-btn")
                                        .role(Role::Button)
                                        .w_full()
                                        .h(px(28.))
                                        .rounded(px(7.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap_1p5()
                                        .cursor_pointer()
                                        .text_size(px(12.))
                                        .text_color(theme.accent)
                                        .hover(|s| s.bg(theme.sidebar_selected))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reset_filters(cx);
                                        }))
                                        .child(icon("rotate-ccw", 12.).text_color(theme.accent))
                                        .child("Reset filters"),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    pub fn set_theme_mode(&mut self, mode: theme::ThemeMode, cx: &mut Context<Self>) {
        self.theme_mode = mode;
        let theme_str = match mode {
            theme::ThemeMode::Light => "light",
            theme::ThemeMode::Dark => "dark",
            theme::ThemeMode::System => "system",
        }
        .to_string();
        crate::config::Config::update(|config| {
            config.theme = theme_str;
        });
        cx.notify();
    }

    fn render_more_menu(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> AnyElement {
        let menu_w = 256.;
        let win_w = self.window_size.0 as f32;
        let left = self
            .more_bounds
            .map(|b| f32::from(b.left()) + f32::from(b.size.width) / 2. - menu_w / 2.)
            .unwrap_or(win_w - menu_w - 200.)
            .clamp(12., (win_w - menu_w - 12.).max(12.));
        let top = self
            .more_bounds
            .map(|b| f32::from(b.bottom()) + 8.)
            .unwrap_or(if self.window_size.0 < 900 { 96. } else { 52. });
        let epoch = self.popover_epoch;

        let card_bg: Hsla = if theme.is_dark {
            gpui::rgba(0x1c1f26f7).into()
        } else {
            gpui::rgba(0xfafbfcf8).into()
        };
        let rule_color: Hsla = if theme.is_dark {
            gpui::rgba(0xffffff14).into()
        } else {
            gpui::rgba(0x00000010).into()
        };
        let track_bg: Hsla = if theme.is_dark {
            gpui::rgba(0x00000038).into()
        } else {
            gpui::rgba(0x0000000b).into()
        };
        let thumb_bg: Hsla = if theme.is_dark {
            gpui::rgba(0xffffff24).into()
        } else {
            gpui::rgb(0xffffff).into()
        };
        let thumb_border: Hsla = if theme.is_dark {
            gpui::rgba(0xffffff1f).into()
        } else {
            gpui::rgba(0x00000014).into()
        };

        let is_grid = self.view_mode == ViewMode::Grid;
        let view_mode_text = if is_grid {
            "Switch to List View"
        } else {
            "Switch to Grid View"
        };
        let view_mode_icon = if is_grid { "list" } else { "grid" };
        let hidden_text = if self.show_hidden {
            "Hide Hidden Files"
        } else {
            "Show Hidden Files"
        };

        let theme_idx = match self.theme_mode {
            theme::ThemeMode::System => 0,
            theme::ThemeMode::Light => 1,
            theme::ThemeMode::Dark => 2,
        };
        let track_inner_w = 238.;
        let seg_w = track_inner_w / 3.;

        div()
            .id("more-menu-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x00000000))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_more_menu = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("more-menu-card")
                    .absolute()
                    .left(px(left))
                    .w(px(menu_w))
                    .bg(card_bg)
                    .border_1()
                    .border_color(theme.surface_border)
                    .shadow(theme::popover_shadows(theme))
                    .rounded(px(14.))
                    .max_h(px((self.window_size.1 as f32 - top - 16.).max(80.)))
                    .overflow_y_scroll()
                    .p(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .with_animation(
                        ("more-menu-enter", epoch),
                        crate::ui::spring::SPRING_SILKY.into_animation(240),
                        move |card, progress| {
                            let y = top - 8. * (1. - progress);
                            card.top(px(y)).opacity(progress.clamp(0., 1.))
                        },
                    )
                    // Theme switcher with sliding spring pill
                    .child(
                        div()
                            .px_2()
                            .pt_1()
                            .pb_0p5()
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_muted)
                            .child("THEME"),
                    )
                    .child(
                        div()
                            .id("more-theme-track")
                            .relative()
                            .w(px(track_inner_w + 6.))
                            .h(px(30.))
                            .p(px(3.))
                            .rounded(px(9.))
                            .bg(track_bg)
                            .border_1()
                            .border_color(rule_color)
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .id("more-theme-pill")
                                    .absolute()
                                    .top(px(2.))
                                    .bottom(px(2.))
                                    .w(px(seg_w))
                                    .rounded(px(6.5))
                                    .bg(thumb_bg)
                                    .border_1()
                                    .border_color(thumb_border)
                                    .shadow(theme::control_shadow(theme))
                                    .with_spring(
                                        "more-theme-pill",
                                        gpui::SpringAnimation::new(gpui::SpringConfig::new(
                                            420.0, 34.0, 0.65,
                                        ))
                                        .to(3. + theme_idx as f32 * seg_w),
                                        |pill, x| pill.left(px(x)),
                                    ),
                            )
                            .children(
                                [
                                    (
                                        "theme-btn-system",
                                        "Auto",
                                        "sliders",
                                        theme::ThemeMode::System,
                                    ),
                                    (
                                        "theme-btn-light",
                                        "Light",
                                        "nav-sun",
                                        theme::ThemeMode::Light,
                                    ),
                                    ("theme-btn-dark", "Dark", "nav-moon", theme::ThemeMode::Dark),
                                ]
                                .into_iter()
                                .map(|(id, label, glyph, mode)| {
                                    let active = self.theme_mode == mode;
                                    div()
                                        .id(id)
                                        .role(Role::Button)
                                        .relative()
                                        .flex_1()
                                        .h_full()
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap_1()
                                        .text_size(px(11.5))
                                        .font_weight(if active {
                                            gpui::FontWeight::SEMIBOLD
                                        } else {
                                            gpui::FontWeight::NORMAL
                                        })
                                        .text_color(if active {
                                            theme.text_primary
                                        } else {
                                            theme.text_muted
                                        })
                                        .when(!active, |d| {
                                            d.hover(|s| s.text_color(theme.text_primary))
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_theme_mode(mode, cx);
                                        }))
                                        .child(icon(glyph, 12.).text_color(if active {
                                            theme.text_primary
                                        } else {
                                            theme.text_muted
                                        }))
                                        .child(label)
                                }),
                            ),
                    )
                    .child(div().h(px(1.)).mx_2().my_1().bg(rule_color))
                    .children(
                        [
                            (
                                "more-view",
                                view_mode_text,
                                view_mode_icon,
                                None,
                                PaletteAction::ToggleViewMode,
                            ),
                            (
                                "more-hidden",
                                hidden_text,
                                "eye",
                                Some("Hidden files"),
                                PaletteAction::ToggleHidden,
                            ),
                            (
                                "more-properties",
                                "Properties",
                                "sliders",
                                Some("Properties"),
                                PaletteAction::ToggleInspector,
                            ),
                            (
                                "more-folder",
                                "New Folder",
                                "folder-01",
                                Some("New folder"),
                                PaletteAction::NewFolder,
                            ),
                            (
                                "more-terminal",
                                "Open Terminal",
                                "nav-terminal",
                                None,
                                PaletteAction::OpenTerminal,
                            ),
                            (
                                "more-refresh",
                                "Refresh",
                                "rotate-cw",
                                Some("Refresh"),
                                PaletteAction::Refresh,
                            ),
                            (
                                "more-settings",
                                "Settings…",
                                "settings",
                                None,
                                PaletteAction::OpenSettings,
                            ),
                        ]
                        .into_iter()
                        .map(|(id, label, glyph, command, action)| {
                            let key = command.and_then(|name| {
                                comfort::SHORTCUTS.iter().find(|(k, _)| *k == name).map(
                                    |(_, default)| {
                                        self.comfort
                                            .shortcuts
                                            .get(name)
                                            .map(String::as_str)
                                            .unwrap_or(default)
                                            .to_owned()
                                    },
                                )
                            });
                            let enabled = !matches!(action, PaletteAction::ToggleInspector)
                                || self.selected_index.is_some();
                            theme::menu_item(id, label, glyph, key, enabled, theme).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if enabled {
                                        this.show_more_menu = false;
                                        this.execute_palette_action(action.clone(), cx);
                                    }
                                }),
                            )
                        }),
                    ),
            )
            .into_any_element()
    }

    fn render_active_filters_bar(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> Div {
        div()
            .h(px(28.))
            .px_3()
            .border_b_1()
            .border_color(theme.surface_border)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme.text_faint)
                            .child("Active Filters:"),
                    )
                    .when_some(self.extended_search.as_ref(), |d, (query, _)| {
                        d.child(
                            div()
                                .max_w(px(300.))
                                .truncate()
                                .text_size(px(11.))
                                .text_color(theme.accent)
                                .child(query.clone()),
                        )
                    })
                    .when(self.type_filter != TypeFilter::All, |d| {
                        d.child(
                            div()
                                .id("active-filter-type-chip")
                                .px_2()
                                .py_0p5()
                                .rounded(px(4.))
                                .bg(theme.accent.opacity(0.15))
                                .border_1()
                                .border_color(theme.accent.opacity(0.3))
                                .flex()
                                .items_center()
                                .gap_1()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.type_filter = TypeFilter::All;
                                    this.filters_changed(cx);
                                }))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(theme.accent)
                                        .child(format!("{:?} ✕", self.type_filter)),
                                ),
                        )
                    })
                    .when(self.date_filter != DateFilter::Any, |d| {
                        d.child(
                            div()
                                .id("active-filter-date-chip")
                                .px_2()
                                .py_0p5()
                                .rounded(px(4.))
                                .bg(theme.accent.opacity(0.15))
                                .border_1()
                                .border_color(theme.accent.opacity(0.3))
                                .flex()
                                .items_center()
                                .gap_1()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.date_filter = DateFilter::Any;
                                    this.filters_changed(cx);
                                }))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(theme.accent)
                                        .child(format!("{:?} ✕", self.date_filter)),
                                ),
                        )
                    })
                    .when(self.size_filter != SizeFilter::Any, |d| {
                        d.child(
                            div()
                                .id("active-filter-size-chip")
                                .px_2()
                                .py_0p5()
                                .rounded(px(4.))
                                .bg(theme.accent.opacity(0.15))
                                .border_1()
                                .border_color(theme.accent.opacity(0.3))
                                .flex()
                                .items_center()
                                .gap_1()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.size_filter = SizeFilter::Any;
                                    this.filters_changed(cx);
                                }))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(theme.accent)
                                        .child(format!("{:?} ✕", self.size_filter)),
                                ),
                        )
                    }),
            )
            .child(
                theme_button("clear-all-filters-chip", ButtonLook::Ghost, theme)
                    .on_click(cx.listener(|this, _, _, cx| this.reset_filters(cx)))
                    .child("Clear All"),
            )
    }

    fn get_palette_items(&self) -> Vec<PaletteItem> {
        let q = self.command_palette_query.trim().to_lowercase();
        let mut items = Vec::new();

        let mut nav = Vec::new();
        let mut nav_paths = Vec::new();
        let mut push_nav = |title: &str,
                            icon_name: &'static str,
                            shortcut: &'static str,
                            path: Option<PathBuf>| {
            if let Some(p) = path
                && !nav_paths.contains(&p)
            {
                let path_display = p.to_string_lossy().to_string();
                nav_paths.push(p.clone());
                nav.push(PaletteItem {
                    section: "Navigation",
                    title: title.to_string(),
                    subtitle: Some(path_display),
                    icon_name,
                    shortcut: Some(shortcut),
                    action: PaletteAction::Navigate(p),
                });
            }
        };

        push_nav("Home", "home", "H", dirs::home_dir());
        push_nav("Desktop", "app-window", "K", dirs::desktop_dir());
        push_nav("Documents", "document", "O", dirs::document_dir());
        push_nav("Downloads", "download", "D", dirs::download_dir());
        push_nav("Pictures", "image", "I", dirs::picture_dir());
        push_nav("Videos", "video", "V", dirs::video_dir());
        push_nav("Music", "audio", "S", dirs::audio_dir());

        let pinned: Vec<PaletteItem> = self
            .pinned
            .iter()
            .filter(|p| !nav_paths.contains(p))
            .filter_map(|p| {
                let title = p.file_name()?.to_string_lossy().into_owned();
                Some(PaletteItem {
                    section: "Pinned",
                    title,
                    subtitle: Some(p.to_string_lossy().into_owned()),
                    icon_name: "bookmark",
                    shortcut: None,
                    action: PaletteAction::Navigate(p.clone()),
                })
            })
            .collect();

        for item in nav {
            if q.is_empty()
                || item.title.to_lowercase().contains(&q)
                || item
                    .subtitle
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&q)
            {
                items.push(item);
            }
        }
        for item in pinned {
            if q.is_empty()
                || item.title.to_lowercase().contains(&q)
                || item
                    .subtitle
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&q)
            {
                items.push(item);
            }
        }

        if !q.is_empty() {
            let mut folder_matches = 0;
            let mut file_matches = 0;

            for entry in &self.palette_search_results {
                let rel_parent = entry
                    .path
                    .parent()
                    .and_then(|parent| parent.strip_prefix(&self.current_path).ok())
                    .filter(|rel| !rel.as_os_str().is_empty())
                    .map(|rel| rel.to_string_lossy().into_owned());
                if entry.is_directory {
                    if folder_matches < 40 {
                        folder_matches += 1;
                        let subtitle =
                            rel_parent.unwrap_or_else(|| entry.path.to_string_lossy().into_owned());
                        items.push(PaletteItem {
                            section: "Folders",
                            title: entry.name.clone(),
                            subtitle: Some(subtitle),
                            icon_name: "folder",
                            shortcut: None,
                            action: PaletteAction::Navigate(entry.path.clone()),
                        });
                    }
                } else if file_matches < 60 {
                    file_matches += 1;
                    let subtitle = match rel_parent {
                        Some(parent) => format!(
                            "{} • {} • {}",
                            parent,
                            entry.type_description(),
                            entry.formatted_size()
                        ),
                        None => {
                            format!("{} • {}", entry.type_description(), entry.formatted_size())
                        }
                    };
                    items.push(PaletteItem {
                        section: "Files",
                        title: entry.name.clone(),
                        subtitle: Some(subtitle),
                        icon_name: entry.icon_name,
                        shortcut: None,
                        action: PaletteAction::OpenFile(entry.path.clone()),
                    });
                }
            }
        }

        items
    }

    fn start_palette_search(&mut self, cx: &mut Context<Self>) {
        self.palette_search_cancel.store(true, Ordering::Relaxed);
        let q = self.command_palette_query.trim().to_lowercase();
        if q.is_empty() {
            self.palette_search_results.clear();
            self.palette_search_busy = false;
            return;
        }
        let show_hidden = self.show_hidden;
        let root = self.current_path.clone();
        self.palette_search_results = self
            .entries
            .iter()
            .filter(|e| (show_hidden || !e.is_hidden) && e.name_lower.contains(&q))
            .take(100)
            .cloned()
            .collect();
        self.palette_search_busy = true;

        let cancel = Arc::new(AtomicBool::new(false));
        self.palette_search_cancel = cancel.clone();
        let (sender, receiver) = channel();
        crate::filesystem::scanner::recursive_search_with_options(
            root.clone(),
            q,
            self.palette_ignore_junk,
            self.palette_case_sensitive,
            show_hidden,
            100,
            cancel.clone(),
            sender,
        );

        cx.spawn(async move |this, cx| {
            let mut collected: Vec<FileEntry> = Vec::new();
            loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let mut changed = false;
                let mut finished = false;
                while let Ok(msg) = receiver.try_recv() {
                    match msg {
                        ScanMessage::Batch(batch) => {
                            for entry in batch {
                                if !show_hidden {
                                    let hidden_in_tree =
                                        entry.path.strip_prefix(&root).ok().is_some_and(|rel| {
                                            rel.components().any(|c| {
                                                c.as_os_str().as_encoded_bytes().starts_with(b".")
                                            })
                                        });
                                    if entry.is_hidden || hidden_in_tree {
                                        continue;
                                    }
                                }
                                collected.push(entry);
                                changed = true;
                                if collected.len() >= 100 {
                                    cancel.store(true, Ordering::Relaxed);
                                    finished = true;
                                    break;
                                }
                            }
                            if finished {
                                break;
                            }
                        }
                        ScanMessage::Completed { .. } | ScanMessage::Error(_) => {
                            finished = true;
                        }
                    }
                }
                if changed || finished {
                    let snapshot = (changed || finished).then(|| collected.clone());
                    let stop = finished;
                    let update = this.update(cx, |win, cx| {
                        if !Arc::ptr_eq(&win.palette_search_cancel, &cancel) {
                            return;
                        }
                        if let Some(results) = snapshot {
                            win.palette_search_results = results;
                        }
                        if stop {
                            win.palette_search_busy = false;
                        }
                        cx.notify();
                    });
                    if update.is_err() || stop {
                        break;
                    }
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
            }
        })
        .detach();
    }

    pub fn open_command_palette(&mut self, initial_query: Option<&str>, cx: &mut Context<Self>) {
        self.show_command_palette = true;
        let q = initial_query.unwrap_or("").to_string();
        self.command_palette_query = q;
        self.command_palette_selected = 0;
        self.command_palette_has_query = !self.command_palette_query.trim().is_empty();
        self.command_palette_search_epoch = 0;
        self.start_palette_search(cx);
        cx.notify();
    }

    pub fn close_command_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_search_cancel.store(true, Ordering::Relaxed);
        self.palette_search_results.clear();
        self.palette_search_busy = false;
        self.show_command_palette = false;
        self.command_palette_query.clear();
        self.command_palette_has_query = false;
        self.command_palette_search_epoch = 0;
        cx.notify();
    }

    pub fn update_command_palette_query(&mut self, new_query: String, cx: &mut Context<Self>) {
        let had_query = self.command_palette_has_query;
        self.command_palette_query = new_query;
        self.command_palette_selected = 0;
        let has_query = !self.command_palette_query.trim().is_empty();
        if has_query != had_query {
            self.command_palette_has_query = has_query;
            self.command_palette_search_epoch = self.command_palette_search_epoch.wrapping_add(1);
        }
        self.start_palette_search(cx);
        cx.notify();
    }

    pub fn execute_palette_action(&mut self, action: PaletteAction, cx: &mut Context<Self>) {
        self.close_command_palette(cx);
        match action {
            PaletteAction::Navigate(path) => {
                self.navigate_to(path, cx);
            }
            PaletteAction::NewFolder => {
                self.create_new_folder(cx);
            }
            PaletteAction::ToggleViewMode => {
                let next = if self.view_mode == ViewMode::Grid {
                    ViewMode::List
                } else {
                    ViewMode::Grid
                };
                self.set_view_mode(next, cx);
            }
            PaletteAction::ToggleHidden => {
                self.toggle_hidden(cx);
            }
            PaletteAction::ToggleInspector => {
                self.toggle_inspector(cx);
            }
            PaletteAction::OpenTerminal => {
                self.open_terminal_with_status(&self.current_path.clone(), cx);
            }
            PaletteAction::OpenSettings => {
                self.popover_epoch = self.popover_epoch.wrapping_add(1);
                self.show_settings_modal = true;
                cx.notify();
            }
            PaletteAction::Refresh => {
                self.refresh(cx);
            }
            PaletteAction::OpenFile(path) => {
                self.open_path_with_status(&path, cx);
            }
        }
    }

    fn render_command_palette(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = self.get_palette_items();
        let selected_idx = if items.is_empty() {
            0
        } else {
            self.command_palette_selected.min(items.len() - 1)
        };

        let mut rendered_items = Vec::new();
        let mut last_section = "";
        let mut row_top = 0.0;
        let mut highlight = None;

        for (idx, item) in items.iter().enumerate() {
            if item.section != last_section {
                row_top += 29.0;
                last_section = item.section;
                rendered_items.push(
                    div()
                        .px_2p5()
                        .h(px(29.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text_muted)
                        .child(item.section)
                        .into_any_element(),
                );
            }

            let is_selected = idx == selected_idx;
            let action = item.action.clone();
            let title = item.title.clone();
            let subtitle = match item.section {
                "Navigation" | "Pinned" => None,
                _ => item.subtitle.clone(),
            };
            let row_height = if subtitle.is_some() { 38.0 } else { 33.0 };
            if is_selected {
                highlight = Some((row_top, row_height));
            }
            row_top += row_height;
            let icon_name = item.icon_name;
            let shortcut = item.shortcut;

            let row =
                div()
                    .id(ElementId::from(format!("palette-item-{}", idx)))
                    .h(px(row_height))
                    .flex_shrink_0()
                    .px_2p5()
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(move |this, _ev: &MouseMoveEvent, _, cx| {
                        if this.command_palette_selected != idx {
                            this.command_palette_selected = idx;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.execute_palette_action(action.clone(), cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(icon_name, 15.).flex_shrink_0().text_color(
                                if is_selected {
                                    theme.text_primary
                                } else {
                                    theme.text_muted
                                },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .line_height(px(17.))
                                            .font_weight(if is_selected {
                                                gpui::FontWeight::SEMIBOLD
                                            } else {
                                                gpui::FontWeight::NORMAL
                                            })
                                            .text_color(theme.text_primary)
                                            .truncate()
                                            .child(title),
                                    )
                                    .when_some(subtitle, |d, sub| {
                                        d.child(
                                            div()
                                                .text_size(px(11.))
                                                .line_height(px(14.))
                                                .text_color(theme.text_muted)
                                                .truncate()
                                                .child(sub),
                                        )
                                    }),
                            ),
                    )
                    .when_some(shortcut, |d, sc| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .ml_2()
                                .text_size(px(11.))
                                .text_color(theme.text_muted)
                                .child(sc),
                        )
                    })
                    .into_any_element();

            rendered_items.push(row);
        }

        let action_verb = if let Some(item) = items.get(selected_idx) {
            match item.section {
                "Navigation" | "Pinned" | "Folders" => "Go to folder",
                "Files" => "Open file",
                _ => "Open",
            }
        } else {
            "Open"
        };

        // Live preview of highlighted palette item
        let selected_item = items.get(selected_idx);
        let preview_pane = if let Some(item) = selected_item {
            let item_action = item.action.clone();
            let mut preview_file: Option<FileEntry> = None;

            if let PaletteAction::OpenFile(path) | PaletteAction::Navigate(path) = &item_action {
                preview_file = self
                    .entries
                    .iter()
                    .chain(self.palette_search_results.iter())
                    .find(|e| &e.path == path)
                    .cloned();
            }

            if let Some(entry) = preview_file {
                let thumb_path = if self.enable_thumbnails {
                    self.thumbnails
                        .get_thumbnail_path(&entry.path, entry.content_type, entry.size)
                } else {
                    None
                };

                let parent_folder = entry
                    .path
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "/".to_string());

                div()
                    .w(px(310.))
                    .h_full()
                    .bg(if theme.is_dark {
                        gpui::rgba(0x00000018)
                    } else {
                        gpui::rgba(0x00000006)
                    })
                    .border_l_1()
                    .border_color(theme.surface_border)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_3()
                            // Thumbnail / Icon card - bigger preview!
                            .child(
                                div()
                                    .h(px(142.))
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap_2()
                                    .overflow_hidden()
                                    .child(match thumb_path {
                                        Some(p) => img(p)
                                            .max_h(px(132.))
                                            .max_w(px(270.))
                                            .rounded(px(8.))
                                            .into_any_element(),
                                        None => div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(if entry.is_directory {
                                                img(self.folder_icon_asset(&entry.path))
                                                    .size(px(72.))
                                                    .into_any_element()
                                            } else {
                                                img(SharedString::from(format!(
                                                    "{}.svg",
                                                    entry.icon_name
                                                )))
                                                .size(px(72.))
                                                .into_any_element()
                                            })
                                            .into_any_element(),
                                    }),
                            )
                            // Title
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .text_center()
                                    .max_w_full()
                                    .overflow_hidden()
                                    .child(entry.name.clone()),
                            )
                            // Metadata Table (clean, no permissions row!)
                            .child(
                                div()
                                    .w_full()
                                    .pt_3()
                                    .border_t_1()
                                    .border_color(theme.surface_border)
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .text_size(px(11.))
                                    .child(
                                        div()
                                            .flex()
                                            .justify_between()
                                            .items_center()
                                            .child(div().text_color(theme.text_faint).child("Type"))
                                            .child(
                                                div()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child(entry.type_description()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .justify_between()
                                            .items_center()
                                            .child(div().text_color(theme.text_faint).child("Size"))
                                            .child(
                                                div()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child(self.display_size(&entry)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_color(theme.text_faint)
                                                    .child("Modified"),
                                            )
                                            .child(
                                                div()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child(entry.formatted_modified()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div().text_color(theme.text_faint).child("Where"),
                                            )
                                            .child(
                                                div()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_muted)
                                                    .child(parent_folder),
                                            ),
                                    ),
                            ),
                    )
            } else {
                div()
                    .w(px(310.))
                    .h_full()
                    .bg(if theme.is_dark {
                        gpui::rgba(0x00000018)
                    } else {
                        gpui::rgba(0x00000006)
                    })
                    .border_l_1()
                    .border_color(theme.surface_border)
                    .p_4()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(icon(item.icon_name, 56.).text_color(theme.accent))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(item.title.clone()),
                    )
                    .when_some(item.subtitle.clone(), |d, sub| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.text_muted)
                                .text_center()
                                .child(sub),
                        )
                    })
                    .when_some(item.shortcut, |d, sc| {
                        d.child(
                            div()
                                .px_2p5()
                                .py_1()
                                .rounded(px(4.))
                                .bg(theme.button_fill)
                                .border_1()
                                .border_color(theme.button_border)
                                .text_size(px(11.))
                                .text_color(theme.text_primary)
                                .child(format!("Shortcut: {}", sc)),
                        )
                    })
            }
        } else {
            div()
                .w(px(310.))
                .h_full()
                .bg(if theme.is_dark {
                    gpui::rgba(0x00000018)
                } else {
                    gpui::rgba(0x00000006)
                })
                .border_l_1()
                .border_color(theme.surface_border)
                .p_4()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(theme.text_faint)
                .child("Select an item to preview")
        };

        let has_query = self.command_palette_has_query;
        let search_epoch = self.command_palette_search_epoch;

        let card = div()
            .id("command-palette-card")
            .relative()
            .h(px(420.))
            .max_h_full()
            .bg(if theme.is_dark {
                gpui::rgba(0x1b1d24f5)
            } else {
                gpui::rgba(0xfcfcfdf8)
            })
            .border_1()
            .border_color(if theme.is_dark {
                gpui::rgba(0xffffff1c)
            } else {
                gpui::rgba(0x00000014)
            })
            .shadow(theme::floating_panel_shadows(theme))
            .rounded(px(14.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .with_animation(
                ("command-palette-width-spring", search_epoch),
                crate::ui::spring::SPRING_SILKY.into_animation(340),
                move |card_div, progress| {
                    let w = if search_epoch == 0 {
                        if has_query { 780.0 } else { 470.0 }
                    } else if has_query {
                        470.0 + (780.0 - 470.0) * progress
                    } else {
                        780.0 - (780.0 - 470.0) * progress
                    };
                    card_div.w(px(w.max(460.0).min(800.0)))
                },
            );

        let card = card
            // Header Input Row
            .child(
                div()
                    .min_h(px(34.))
                    .flex_shrink_0()
                    .mx_2()
                    .mt_2()
                    .px_2()
                    .rounded(px(8.))
                    .bg(theme.search_fill)
                    .border_1()
                    .border_color(theme.surface_border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                icon("search", 15.)
                                    .flex_shrink_0()
                                    .text_color(theme.text_muted),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .min_w_0()
                                    .truncate()
                                    .text_color(if self.command_palette_query.is_empty() {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(if self.command_palette_query.is_empty() {
                                        "Search files and folders...".to_string()
                                    } else {
                                        format!("{}|", self.command_palette_query)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                theme_button(
                                    "palette-ignore-toggle",
                                    if self.palette_ignore_junk {
                                        ButtonLook::Primary
                                    } else {
                                        ButtonLook::Ghost
                                    },
                                    theme,
                                )
                                .h(px(22.))
                                .px_1p5()
                                .text_size(px(10.))
                                .child("Ignore")
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.palette_ignore_junk = !this.palette_ignore_junk;
                                        this.start_palette_search(cx);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                theme_button(
                                    "palette-case-toggle",
                                    if self.palette_case_sensitive {
                                        ButtonLook::Primary
                                    } else {
                                        ButtonLook::Ghost
                                    },
                                    theme,
                                )
                                .h(px(22.))
                                .px_1p5()
                                .text_size(px(10.))
                                .child("Aa")
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.palette_case_sensitive = !this.palette_case_sensitive;
                                        this.start_palette_search(cx);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                icon_button("close-palette", "cancel-01", false, true, theme)
                                    .size(px(24.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_command_palette(cx);
                                    })),
                            ),
                    ),
            )
            // Split Body: Left List + Right Preview
            .child(
                div()
                    .flex_1()
                    .flex()
                    .overflow_hidden()
                    // Left list & footer (pinned at 468px)
                    .child(
                        div()
                            .w(px(468.))
                            .flex_shrink_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id("palette-items-list")
                                    .flex_1()
                                    .overflow_y_scroll()
                                    .px_2()
                                    .pb_2()
                                    .flex()
                                    .flex_col()
                                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                                    .child(
                                        div()
                                            .relative()
                                            .flex()
                                            .flex_col()
                                            .when_some(highlight, |list, (top, height)| {
                                                list.child(
                                                    div()
                                                        .id("palette-hover-pill")
                                                        .absolute()
                                                        .left_0()
                                                        .right_0()
                                                        .rounded(px(8.))
                                                        .bg(theme.sidebar_selected)
                                                        .with_spring(
                                                            "palette-hover-position",
                                                            gpui::SpringAnimation::new(
                                                                gpui::SpringConfig::new(
                                                                    420.0, 32.0, 0.55,
                                                                ),
                                                            )
                                                            .to(top),
                                                            move |pill, y| {
                                                                pill.top(px(y)).h(px(height))
                                                            },
                                                        ),
                                                )
                                            })
                                            .children(rendered_items),
                                    ),
                            ),
                    )
                    // Right Preview Pane with Spring Fade & Reveal
                    .child(
                        div()
                            .w(px(310.))
                            .flex_shrink_0()
                            .h_full()
                            .overflow_hidden()
                            .with_animation(
                                ("palette-preview-fade", search_epoch),
                                crate::ui::spring::SPRING_SILKY.into_animation(300),
                                move |fade_div, progress| {
                                    let opacity = if search_epoch == 0 {
                                        if has_query { 1.0 } else { 0.0 }
                                    } else {
                                        let p = progress.clamp(0.0, 1.0);
                                        if has_query { p } else { 1.0 - p }
                                    };
                                    fade_div.opacity(opacity)
                                },
                            )
                            .child(
                                div()
                                    .id("palette-preview-scroll")
                                    .h_full()
                                    .overflow_y_scroll()
                                    .child(preview_pane),
                            ),
                    ),
            )
            // Shared footer across results and preview.
            .child(
                div()
                    .h(px(32.))
                    .flex_shrink_0()
                    .px_3()
                    .border_t_1()
                    .border_color(theme.surface_border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.))
                    .text_color(theme.text_muted)
                    .child(if self.palette_search_busy {
                        "Searching…"
                    } else {
                        ""
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(action_verb)
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(theme.text_muted)
                                            .child("↵"),
                                    ),
                            )
                            .child(
                                div().flex().items_center().gap_1p5().child("Close").child(
                                    div()
                                        .px_1()
                                        .py_0p5()
                                        .rounded(px(3.))
                                        .bg(theme.button_fill)
                                        .border_1()
                                        .border_color(theme.button_border)
                                        .text_size(px(9.))
                                        .text_color(theme.text_muted)
                                        .child("Esc"),
                                ),
                            ),
                    ),
            );

        div()
            .id("command-palette-backdrop")
            .absolute()
            .inset_0()
            .bg(if theme.is_dark {
                gpui::rgba(0x00000045)
            } else {
                gpui::rgba(0x0000001c)
            })
            .flex()
            .items_center()
            .justify_center()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_command_palette(cx);
            }))
            .child(card)
            .into_any_element()
    }

    fn render_traffic_lights(&self, cx: &mut Context<Self>) -> Div {
        div()
            .h(px(TITLE_BAR_HEIGHT))
            .pl(px(16.))
            .pr_3()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .id("traffic-light-close")
                    .size(px(12.))
                    .rounded_full()
                    .bg(theme::mac_close())
                    .border_1()
                    .border_color(gpui::rgba(0x00000040))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .active(|s| s.opacity(0.7))
                    .on_click(cx.listener(|this, _, window, _| {
                        this.save_session();
                        window.remove_window();
                    })),
            )
            .child(
                div()
                    .id("traffic-light-minimize")
                    .size(px(12.))
                    .rounded_full()
                    .bg(theme::mac_minimize())
                    .border_1()
                    .border_color(gpui::rgba(0x00000040))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .active(|s| s.opacity(0.7))
                    .on_click(cx.listener(|_, _, window, _| {
                        window.minimize_window();
                    })),
            )
            .child(
                div()
                    .id("traffic-light-zoom")
                    .size(px(12.))
                    .rounded_full()
                    .bg(theme::mac_zoom())
                    .border_1()
                    .border_color(gpui::rgba(0x00000040))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .active(|s| s.opacity(0.7))
                    .on_click(cx.listener(|_, _, window, _| {
                        window.zoom_window();
                    })),
            )
    }

    fn render_sidebar(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> Div {
        let tags: Vec<(String, String, Hsla)> = self
            .tag_defs
            .iter()
            .enumerate()
            .map(|(i, def)| {
                (
                    format!("tag-{i}"),
                    def.name.clone(),
                    tags_modal::parse_tag_color(&def.color),
                )
            })
            .collect();
        let section_rule = || {
            div().h(px(1.)).mx_2().bg(if theme.is_dark {
                gpui::rgba(0xffffff12)
            } else {
                gpui::rgba(0x00000010)
            })
        };
        let system_drive = self
            .drives
            .iter()
            .find(|d| d.mount().as_deref() == Some(Path::new("/")))
            .and_then(|d| d.usage.map(|(used, total)| (d.title(), used, total)));

        div()
            .w(px(theme::SIDEBAR_PANEL_WIDTH))
            .h_full()
            .flex_shrink_0()
            .relative()
            .bg(theme.sidebar)
            .rounded(px(RADIUS_SIDEBAR))
            .border_1()
            .border_color(theme.sidebar_border)
            .shadow(theme::sidebar_shadows(theme))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(self.render_traffic_lights(cx))
            .child(
                div()
                    .id("sidebar-sections-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_3p5()
                    .child(self.render_pins(theme, cx))
                    .when(!self.saved_searches.is_empty(), |col| {
                        col.child(section_rule())
                            .child(self.render_smart_folders(theme, cx))
                    })
                    .child(section_rule())
                    .child(self.render_devices(theme, cx))
                    .child(section_rule())
                    .child(self.render_sidebar_tags_section("Tags", tags, theme, cx)),
            )
            // Pinned bottom sidebar footer: Storage summary + Quick Actions
            .child(
                div()
                    .flex_shrink_0()
                    .px_3()
                    .pt_2p5()
                    .pb_2p5()
                    .border_t_1()
                    .border_color(if theme.is_dark {
                        gpui::rgba(0xffffff12)
                    } else {
                        gpui::rgba(0x00000010)
                    })
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when_some(system_drive, |footer, (_, used, total)| {
                        let free = total.saturating_sub(used);
                        let ratio = (used as f32 / total.max(1) as f32).clamp(0.0, 1.0);
                        footer.child(
                            div()
                                .id("sidebar-storage-summary")
                                .role(Role::Button)
                                .p_2()
                                .rounded(px(8.))
                                .bg(if theme.is_dark {
                                    gpui::rgba(0xffffff08)
                                } else {
                                    gpui::rgba(0x00000006)
                                })
                                .border_1()
                                .border_color(if theme.is_dark {
                                    gpui::rgba(0xffffff0f)
                                } else {
                                    gpui::rgba(0x0000000c)
                                })
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.sidebar_hover))
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_storage(this.current_path.clone(), cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .text_size(px(11.5))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .child(
                                                    icon("hard-drive", 12.)
                                                        .text_color(theme.text_muted),
                                                )
                                                .child("Storage"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(theme.text_muted)
                                                .child(format!(
                                                    "{} free",
                                                    crate::utils::format_size(free)
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(3.5))
                                        .rounded_full()
                                        .bg(theme.text_faint.opacity(0.28))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(gpui::relative(ratio))
                                                .rounded_full()
                                                .bg(if ratio > 0.9 {
                                                    gpui::rgb(0xff453a).into()
                                                } else {
                                                    theme.accent
                                                }),
                                        ),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .id("sidebar-quick-term")
                                    .role(Role::Button)
                                    .aria_label("Toggle terminal drawer")
                                    .flex_1()
                                    .h(px(28.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap_1p5()
                                    .text_size(px(11.5))
                                    .text_color(theme.text_muted)
                                    .hover(|s| {
                                        s.bg(theme.sidebar_hover).text_color(theme.text_primary)
                                    })
                                    .on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.toggle_terminal_drawer(cx)
                                        }),
                                    )
                                    .child(icon("nav-terminal", 13.))
                                    .child("Shell"),
                            )
                            .child(
                                div()
                                    .id("sidebar-quick-search")
                                    .role(Role::Button)
                                    .aria_label("Search files")
                                    .flex_1()
                                    .h(px(28.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap_1p5()
                                    .text_size(px(11.5))
                                    .text_color(theme.text_muted)
                                    .hover(|s| {
                                        s.bg(theme.sidebar_hover).text_color(theme.text_primary)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_command_palette(None, cx)
                                    }))
                                    .child(icon("search", 13.))
                                    .child("Find"),
                            )
                            .child(
                                icon_button("sidebar-quick-settings", "settings", false, true, theme)
                                    .size(px(28.))
                                    .aria_label("Settings")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.popover_epoch = this.popover_epoch.wrapping_add(1);
                                        this.show_settings_modal = true;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }

    fn render_sidebar_tags_section(
        &self,
        title: &'static str,
        tags: Vec<(String, String, Hsla)>,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Div {
        let collapsed = self.tags_collapsed;
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .px_2()
                    .pb_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("tags-collapse-toggle")
                            .role(Role::Button)
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .text_size(px(theme::TEXT_CAPTION))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.text_muted)
                            .hover(|s| s.text_color(theme.text_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tags_collapsed = !this.tags_collapsed;
                                cx.notify();
                            }))
                            .child(icon(
                                if collapsed {
                                    "chevron-right"
                                } else {
                                    "chevron-down-hi"
                                },
                                10.,
                            ))
                            .child(title)
                            .when(collapsed && !tags.is_empty(), |row| {
                                row.child(div().ml_1().flex().items_center().gap(px(3.)).children(
                                    tags.iter().take(4).map(|(_, _, color)| {
                                        div().size(px(6.)).rounded_full().bg(*color)
                                    }),
                                ))
                            }),
                    )
                    .child(
                        icon_button("manage-tags-btn", "sliders", false, true, theme)
                            .size(px(20.))
                            .aria_label("Manage tags")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_tag_manager = true;
                                cx.notify();
                            })),
                    ),
            )
            .when(!collapsed, |col| {
                col.child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .when_some(
                            self.sidebar_hover
                                .and_then(|(section, y)| (section == "tag").then_some(y)),
                            |list, hover_y| {
                                list.child(crate::ui::spring::sidebar_hover_pill(
                                    "tag-hover-pill",
                                    hover_y,
                                    theme,
                                ))
                            },
                        )
                        .children(tags.into_iter().enumerate().map(
                            |(tag_idx, (id, label, color))| {
                                let selected_paths = self.selected_paths();
                                let label_filter = label.clone();
                                let label_assign = label.clone();
                                let label_aria = label.clone();
                                let is_active = self.active_tag.as_deref() == Some(label.as_str());
                                let has_tag = !selected_paths.is_empty()
                                    && selected_paths.iter().all(|path| {
                                        self.tags.get(path).is_some_and(|tags| {
                                            tags.iter().any(|tag| tag == &label)
                                        })
                                    });
                                let tag_group = SharedString::from(format!("tag-g-{id}"));
                                let hover_y = tag_idx as f32 * (theme::SIDEBAR_ROW_HEIGHT + 2.);
                                div()
                                    .id(SharedString::from(format!("tag-row-{id}")))
                                    .relative()
                                    .group(tag_group.clone())
                                    .h(px(theme::SIDEBAR_ROW_HEIGHT))
                                    .rounded(px(6.))
                                    .flex()
                                    .items_center()
                                    .when(is_active, |row| row.bg(theme.sidebar_selected))
                                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                        if *hovered {
                                            this.sidebar_hover = Some(("tag", hover_y));
                                            cx.notify();
                                        } else if this.sidebar_hover == Some(("tag", hover_y)) {
                                            this.sidebar_hover = None;
                                            cx.notify();
                                        }
                                    }))
                                    .child(
                                        div()
                                            .id(SharedString::from(id.clone()))
                                            .role(Role::Button)
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .px_2()
                                            .rounded(px(6.))
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .cursor_pointer()
                                            .aria_label(format!(
                                                "Filter this folder by {label_aria}"
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.active_tag = (this.active_tag.as_deref()
                                                    != Some(label_filter.as_str()))
                                                .then(|| label_filter.clone());
                                                this.selected_index = None;
                                                this.scroll_handle = UniformListScrollHandle::new();
                                                this.sort_and_filter();
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .size(px(9.))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(color),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(theme::TEXT_BODY))
                                                    .text_color(if is_active {
                                                        theme.accent
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .child(label.clone()),
                                            ),
                                    )
                                    .when(!selected_paths.is_empty(), |row| {
                                        row.child(
                                            icon_button(
                                                SharedString::from(format!("assign-{id}")),
                                                if has_tag { "check-hi" } else { "add-01" },
                                                has_tag,
                                                true,
                                             theme)
                                            .size(px(22.))
                                            .mr_1()
                                            .opacity(if has_tag { 1.0 } else { 0.0 })
                                            .group_hover(tag_group, |s| s.opacity(1.0))
                                            .aria_label(format!(
                                                "{} {label_aria} tag",
                                                if has_tag { "Remove" } else { "Add" }
                                            ))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    let paths = this.selected_paths();
                                                    if paths.is_empty() {
                                                        return;
                                                    }
                                                    let remove_all = paths.iter().all(|path| {
                                                        this.tags.get(path).is_some_and(|tags| {
                                                            tags.iter().any(|t| t == &label_assign)
                                                        })
                                                    });
                                                    let updated =
                                                        crate::config::Config::update(|config| {
                                                            for path in &paths {
                                                                let has = config
                                                                    .tags
                                                                    .get(path)
                                                                    .is_some_and(|tags| {
                                                                        tags.iter().any(|t| {
                                                                            t == &label_assign
                                                                        })
                                                                    });
                                                                if remove_all == has {
                                                                    config.toggle_tag(
                                                                        path,
                                                                        &label_assign,
                                                                    );
                                                                }
                                                            }
                                                        });
                                                    if let Some(config) = updated {
                                                        this.tags = config.tags;
                                                    }
                                                    this.sort_and_filter();
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                    })
                            },
                        )),
                )
            })
    }

    fn render_pane(&mut self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> AnyElement {
        if self.filtered_indices.is_empty() {
            return div()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.text_faint)
                .text_size(px(theme::TEXT_BODY))
                .child(if let Some(error) = &self.scan_error {
                    format!("Could not open folder: {error}")
                } else if self.active_tag.is_some() {
                    "No files with this tag in this folder".to_owned()
                } else {
                    "This folder is empty".to_owned()
                })
                .into_any_element();
        }

        let sort_arrow = |col: SortBy, reversed: bool| {
            if self.sort_by == col {
                if reversed { " ↓" } else { " ↑" }
            } else {
                ""
            }
        };
        match self.view_mode {
            ViewMode::List => {
                let row_count = if self.expanded_dirs.is_empty() {
                    self.filtered_indices.len()
                } else {
                    self.build_visible_list_rows().len()
                };
                let header_row = div()
                    .h(px(28.))
                    .px_3()
                    .border_b_1()
                    .border_color(theme.surface_border)
                    .flex()
                    .items_center()
                    .text_size(px(theme::TEXT_CAPTION))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(theme.text_faint)
                    .child(
                        div()
                            .id("col-header-name")
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme.text_primary))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.toggle_sort(SortBy::Name, cx)),
                            )
                            .child(format!(
                                "NAME{}",
                                sort_arrow(SortBy::Name, self.sort_reversed)
                            )),
                    )
                    .when(self.show_col_ext, |h| {
                        h.child(div().w(px(64.)).px_1().child("EXT"))
                    })
                    .when(self.show_col_permissions, |h| {
                        h.child(div().w(px(92.)).px_1().child("PERMS"))
                    })
                    .child(
                        div()
                            .id("col-header-size")
                            .w(px(100.))
                            .text_right()
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme.text_primary))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.toggle_sort(SortBy::Size, cx)),
                            )
                            .child(format!(
                                "SIZE{}",
                                sort_arrow(SortBy::Size, self.sort_reversed)
                            )),
                    )
                    .child(
                        div()
                            .id("col-header-type")
                            .w(px(130.))
                            .px_2()
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme.text_primary))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.toggle_sort(SortBy::Type, cx)),
                            )
                            .child(format!(
                                "TYPE{}",
                                sort_arrow(SortBy::Type, self.sort_reversed)
                            )),
                    )
                    .when(self.show_col_owner, |h| {
                        h.child(div().w(px(90.)).px_1().child("OWNER"))
                    })
                    .child(
                        div()
                            .id("col-header-modified")
                            .w(px(140.))
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme.text_primary))
                            .on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_sort(SortBy::Modified, cx)
                                }),
                            )
                            .child(format!(
                                "MODIFIED{}",
                                sort_arrow(SortBy::Modified, self.sort_reversed)
                            )),
                    );

                let list =
                    uniform_list("list-view", row_count, cx.processor(Self::render_list_rows))
                        .track_scroll(&self.scroll_handle)
                        .size_full()
                        .min_h_0();

                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .relative()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(header_row)
                    .child(
                        self.scroll_region_sized(
                            "file-list-rail",
                            list.into_any_element(),
                            self.scroll_handle.0.borrow().base_handle.clone(),
                            Some(
                                (if self.expanded_dirs.is_empty() {
                                    self.filtered_indices.len()
                                } else {
                                    self.build_visible_list_rows().len()
                                }) as f32
                                    * if self.in_trash() {
                                        64.
                                    } else {
                                        theme::ROW_HEIGHT
                                    },
                            ),
                            theme,
                            cx,
                        )
                        .flex_1(),
                    )
                    .into_any_element()
            }
            ViewMode::Grid => {
                let cols = self.grid_cols.max(1);
                let num_rows = (self.filtered_indices.len() + cols - 1) / cols;
                let card_width = self.zoom;
                let thumb_area_height = (card_width * 0.72).clamp(40., 220.);
                let is_compact = card_width < 95.;
                let text_height = (if is_compact {
                    (self.font_size * 2.0).max(28.)
                } else {
                    (self.font_size * 2.8).max(40.)
                }) + if self.in_trash() { 18. } else { 0. };
                let card_height = thumb_area_height + text_height + 20.;
                let content_height = num_rows as f32 * (card_height + 8.) + 24.;

                let grid =
                    uniform_list("grid-view", num_rows, cx.processor(Self::render_grid_rows))
                        .track_scroll(&self.scroll_handle)
                        .size_full()
                        .min_h_0()
                        .p_3();

                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .relative()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        self.scroll_region_sized(
                            "file-grid-rail",
                            grid.into_any_element(),
                            self.scroll_handle.0.borrow().base_handle.clone(),
                            Some(content_height),
                            theme,
                            cx,
                        )
                        .flex_1(),
                    )
                    .into_any_element()
            }
        }
    }

    fn begin_rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return;
        };
        if dirs::data_local_dir().is_some_and(|data| path.starts_with(data.join("Trash/files"))) {
            return;
        }
        let is_dir = path.is_dir();
        self.rename_field.set_text(name);
        self.rename_field.select_stem(is_dir);
        self.path_input_text = name.to_owned();
        self.path_select_all = false;
        self.rename_target = Some(path);
        self.path_editing = true;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn confirm_trash(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.contains(&path) {
            self.selection.clear();
            self.selection.insert(path);
        }
        self.trash_selected(window, cx);
    }

    fn transfer_files(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        move_items: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if destination.starts_with(jobs::trash_root().join("files")) {
            return;
        }
        self.start_transfer(paths, destination, move_items, window, cx);
    }

    fn drop_target(
        element: gpui::Stateful<Div>,
        destination: PathBuf,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let external_destination = destination.clone();
        element
            .on_drop(cx.listener(move |this, file: &DraggedFile, window, cx| {
                this.drag_hover = None;
                this.transfer_files(
                    file.paths
                        .borrow()
                        .iter()
                        .map(|(path, _)| path.clone())
                        .collect(),
                    destination.clone(),
                    !window.modifiers().control,
                    window,
                    cx,
                );
            }))
            .on_drop(
                cx.listener(move |this, files: &gpui::ExternalPaths, window, cx| {
                    this.drag_hover = None;
                    this.transfer_files(
                        files.paths().to_vec(),
                        external_destination.clone(),
                        false,
                        window,
                        cx,
                    );
                }),
            )
    }

    fn folder_drop_target(
        element: gpui::Stateful<Div>,
        destination: PathBuf,
        theme: theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let hover_path = destination.clone();
        Self::drop_target(element, destination, cx)
            .drag_over::<DraggedFile>(move |style, file, _, _| {
                if hover_path != file.path && file.path.parent() != Some(hover_path.as_path()) {
                    style.bg(theme.sidebar_selected).rounded(px(6.))
                } else {
                    style
                }
            })
            .drag_over::<gpui::ExternalPaths>(move |style, _, _, _| {
                style.bg(theme.sidebar_selected).rounded(px(6.))
            })
    }

    fn spring_open_folder(
        element: gpui::Stateful<Div>,
        destination: PathBuf,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        element.on_drag_move(cx.listener(
            move |this, event: &gpui::DragMoveEvent<DraggedFile>, window, cx| {
                let file = event.drag(cx);
                let inside = event.bounds.contains(&event.event.position);
                if !inside
                    || destination == this.current_path
                    || destination == file.path
                    || (file.is_directory && destination.starts_with(&file.path))
                {
                    if this
                        .drag_hover
                        .as_ref()
                        .is_some_and(|(path, _)| path == &destination)
                    {
                        this.drag_hover = None;
                    }
                    return;
                }
                if this
                    .drag_hover
                    .as_ref()
                    .is_some_and(|(path, _)| path == &destination)
                {
                    return;
                }

                let bounds = event.bounds;
                let folder = destination.clone();
                let timer = cx
                    .background_executor()
                    .timer(std::time::Duration::from_millis(650));
                let task = cx.spawn_in(window, async move |view, cx| {
                    timer.await;
                    let _ = cx.update(|window, cx| {
                        if cx.has_active_drag() && bounds.contains(&window.mouse_position()) {
                            let _ = view.update(cx, |this, cx| this.navigate_to(folder, cx));
                        }
                    });
                });
                this.drag_hover = Some((destination.clone(), task));
            },
        ))
    }

    fn drag_scroll_step(&mut self, position: gpui::Point<gpui::Pixels>) -> bool {
        let scroll = self.scroll_handle.0.borrow().base_handle.clone();
        let bounds = scroll.bounds();
        if !bounds.contains(&position) {
            return false;
        }
        let edge = px(36.).min(bounds.size.height / 3.);
        let delta = (edge - (position.y - bounds.top())).max(px(0.))
            - (edge - (bounds.bottom() - position.y)).max(px(0.));
        let offset = scroll.offset();
        let next = (offset.y + delta * 0.3).clamp(-scroll.max_offset().y, px(0.));
        if next == offset.y {
            return false;
        }
        scroll.set_offset(gpui::point(offset.x, next));
        self.drag_hover = None;
        true
    }

    fn start_drag_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag_scroll.is_some() || !self.drag_scroll_step(window.mouse_position()) {
            return;
        }
        let executor = cx.background_executor().clone();
        self.drag_scroll = Some(cx.spawn_in(window, async move |view, cx| {
            loop {
                executor.timer(std::time::Duration::from_millis(16)).await;
                let scrolling = cx
                    .update(|window, cx| {
                        cx.has_active_drag()
                            && view
                                .update(cx, |this, cx| {
                                    if this.drag_scroll_step(window.mouse_position()) {
                                        cx.notify();
                                        true
                                    } else {
                                        false
                                    }
                                })
                                .unwrap_or(false)
                    })
                    .unwrap_or(false);
                if !scrolling {
                    break;
                }
            }
            let _ = view.update(cx, |this, _| this.drag_scroll = None);
        }));
    }

    fn draggable_row(
        element: gpui::Stateful<Div>,
        entry: &FileEntry,
        thumbnail: Option<PathBuf>,
        theme: theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        // GPUI captures the base cursor for dragging; row hover keeps the normal arrow.
        let file = DraggedFile {
            paths: std::rc::Rc::new(std::cell::RefCell::new(vec![(
                entry.path.clone(),
                entry.is_directory,
            )])),
            path: entry.path.clone(),
            is_directory: entry.is_directory,
            icon_name: entry.icon_name,
            thumbnail,
        };
        let measure = cx.weak_entity();
        let measure_path = entry.path.clone();
        let element = element.relative().child(
            gpui::canvas(
                move |bounds, _, cx| {
                    if let Some(view) = measure.upgrade() {
                        view.update(cx, |this, _| {
                            this.row_bounds
                                .entry(measure_path)
                                .or_default()
                                .push(bounds);
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        );
        let weak = cx.weak_entity();
        let element = element
            .on_drag(file, move |file, grab_offset, window, cx| {
                let file = file.clone();
                if let Some(view) = weak.upgrade() {
                    *file.paths.borrow_mut() = view.update(cx, |this, cx| {
                        if this.other_pane.as_ref().is_some_and(|pane| {
                            pane.entries.iter().any(|entry| entry.path == file.path)
                        }) && !this.entries.iter().any(|entry| entry.path == file.path)
                        {
                            this.activate_other(cx);
                        }
                        if !this.selection.contains(&file.path) {
                            this.selection.clear();
                            this.selection.insert(file.path.clone());
                            this.selected_index = this
                                .filtered_indices
                                .iter()
                                .position(|&i| this.entries[i].path == file.path);
                            cx.notify();
                        }
                        this.selected_paths()
                            .into_iter()
                            .map(|path| {
                                let directory = this
                                    .entries
                                    .iter()
                                    .find(|entry| entry.path == path)
                                    .is_some_and(|entry| entry.is_directory);
                                (path, directory)
                            })
                            .collect()
                    });
                }
                let _ = window;
                cx.new(|_| DragPreview {
                    file,
                    grab_offset,
                    theme,
                })
            })
            .external_drag_payload(move |file: &DraggedFile, _, _| {
                Some(gpui::ExternalDragPayload::Files(gpui::FileDragPaths::new(
                    file.paths.borrow().clone(),
                )))
            });
        if entry.is_directory {
            let target = entry.path.clone();
            let element = Self::folder_drop_target(element, target.clone(), theme, cx);
            Self::spring_open_folder(element, target, cx)
        } else {
            element
        }
    }

    fn select_with_keys(&mut self, key: &str, modifiers: gpui::Modifiers, cx: &mut Context<Self>) {
        let Some(last) = self.filtered_indices.len().checked_sub(1) else {
            return;
        };
        let stride = if self.view_mode == ViewMode::Grid {
            self.grid_cols.max(1)
        } else {
            1
        };
        let index = match (key, self.selected_index) {
            ("end", _) => last,
            ("home", _) | (_, None) => 0,
            ("up", Some(i)) => i.saturating_sub(stride),
            ("down", Some(i)) => i.saturating_add(stride).min(last),
            ("left", Some(i)) => i.saturating_sub(1),
            ("right", Some(i)) => i.saturating_add(1).min(last),
            (_, Some(i)) => i.min(last),
        };
        self.choose(index, modifiers, cx);
        self.scroll_handle
            .scroll_to_item(index / stride, gpui::ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open_context_menu(
        &mut self,
        index: usize,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self.entry_at(index) {
            let path = entry.path.clone();
            if !self.selection.contains(&path) {
                self.selection.clear();
                self.selection.insert(path.clone());
            }
            self.context_menu = Some((path, position));
            self.selected_index = Some(index);
            cx.notify();
        }
    }

    fn render_list_rows(
        &mut self,
        range: std::ops::Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = self.active_theme;
        let row_height = if self.in_trash() {
            64.
        } else {
            theme::ROW_HEIGHT
        };
        let visible = if self.expanded_dirs.is_empty() {
            None
        } else {
            Some(self.build_visible_list_rows())
        };
        let flat_mode = visible.is_none();
        range
            .map(|i| {
                let (entry, depth) = match &visible {
                    Some(rows) => (rows[i].0.clone(), rows[i].1),
                    None => (self.entries[self.filtered_indices[i]].clone(), 0),
                };
                let is_selected = self.selection.contains(&entry.path);
                let keyboard_anchor = flat_mode && self.selected_index == Some(i);
                let is_renaming =
                    self.path_editing && self.rename_target.as_ref() == Some(&entry.path);
                let is_expanded = entry.is_directory && self.expanded_dirs.contains(&entry.path);
                let tree_path = entry.path.clone();
                let row_open_path = entry.path.clone();
                let mid_path = entry.path.clone();
                let is_dir = entry.is_directory;
                let thumb_path = if self.enable_thumbnails {
                    self.thumbnails
                        .get_thumbnail_path(&entry.path, entry.content_type, entry.size)
                } else {
                    None
                };

                let list_group = SharedString::from(format!("list-g-{i}"));
                let check_path = entry.path.clone();
                let show_checks = self.selection.len() > 1;
                Self::draggable_row(
                    div().id(ElementId::from(format!("list-row-{}", i))),
                    &entry,
                    thumb_path.clone(),
                    theme,
                    cx,
                )
                .group(list_group.clone())
                .w_full()
                .h(px(row_height))
                .min_h(px(row_height))
                .max_h(px(row_height))
                .flex_shrink_0()
                .px_3()
                .pl(px(12. + depth as f32 * 18.))
                .rounded(px(RADIUS_THUMB))
                .flex()
                .items_center()
                .gap_2()
                .cursor(CursorStyle::ClosedHand)
                .when(is_selected, |d| d.bg(theme.selection))
                .when(keyboard_anchor && !is_selected, |d| {
                    d.bg(theme.card_hover)
                })
                .hover(move |style| {
                    let style = style.cursor(CursorStyle::Arrow);
                    if is_selected {
                        style
                    } else {
                        style.bg(theme.card_hover)
                    }
                })
                .when(show_checks, |row| {
                    row.child(
                        div()
                            .id(("list-check", i))
                            .role(Role::Button)
                            .aria_label("Toggle selection")
                            .flex_shrink_0()
                            .size(px(16.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(if is_selected {
                                theme.accent
                            } else {
                                theme.text_muted.opacity(0.6)
                            })
                            .bg(if is_selected {
                                theme.accent
                            } else {
                                gpui::transparent_black()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if !this.selection.remove(&check_path) {
                                    this.selection.insert(check_path.clone());
                                }
                                this.selected_index = Some(i);
                                cx.notify();
                            }))
                            .when(is_selected, |cb| {
                                cb.child(icon("check-hi", 11.).text_color(gpui::white()))
                            }),
                    )
                })
                .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    if ev.is_middle_click() && is_dir {
                        this.new_tab(mid_path.clone(), cx);
                    } else if ev.is_secondary() && flat_mode {
                        this.open_context_menu(i, ev.position(), cx);
                    } else if ev.is_secondary() {
                        this.selection.clear();
                        this.selection.insert(mid_path.clone());
                        this.context_menu = Some((mid_path.clone(), ev.position()));
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    if ev.click_count() >= 2 {
                        if is_dir {
                            this.navigate_to(row_open_path.clone(), cx);
                        } else {
                            this.open_path_with_status(&row_open_path, cx);
                        }
                    } else if depth == 0 && flat_mode {
                        this.choose(i, ev.modifiers(), cx);
                    } else {
                        this.selection.clear();
                        this.selection.insert(row_open_path.clone());
                        this.selected_index = this
                            .filtered_indices
                            .iter()
                            .position(|&idx| this.entries[idx].path == row_open_path);
                        cx.notify();
                    }
                }))
                .children(self.git_badge(&entry.path))
                // Name & Icon
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .overflow_hidden()
                        .when(is_dir && !self.in_trash(), |row| {
                            row.child(
                                div()
                                    .id(("tree-toggle", i))
                                    .w(px(14.))
                                    .flex_shrink_0()
                                    .text_size(px(11.))
                                    .text_color(theme.text_muted)
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(theme.text_primary))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.toggle_tree_dir(tree_path.clone(), cx);
                                    }))
                                    .child(if is_expanded { "▾" } else { "▸" }),
                            )
                        })
                        .child(match thumb_path {
                            Some(p) => img(p).size(px(18.)).rounded(px(2.)).into_any_element(),
                            None => {
                                if entry.is_directory {
                                    self.folder_visual(&entry, 18.).unwrap_or_else(|| {
                                        img(self.folder_icon_asset(&entry.path))
                                            .size(px(18.))
                                            .into_any_element()
                                    })
                                } else {
                                    img(SharedString::from(format!("{}.svg", entry.icon_name)))
                                        .size(px(18.))
                                        .into_any_element()
                                }
                            }
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(if is_renaming {
                                    div()
                                        .px_1()
                                        .rounded(px(4.))
                                        .bg(theme.search_fill)
                                        .border_1()
                                        .border_color(theme.accent)
                                        .child(self.rename_field.render_contents(
                                            "Name…",
                                            self.font_size,
                                            &theme,
                                        ))
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_size(px(self.font_size))
                                        .text_color(theme.text_primary)
                                        .font_weight(if entry.is_directory {
                                            gpui::FontWeight::SEMIBOLD
                                        } else {
                                            gpui::FontWeight::NORMAL
                                        })
                                        .truncate()
                                        .child(entry.name.clone())
                                        .into_any_element()
                                })
                                .children(self.comfort.trash_dates.get(&entry.path).map(|date| {
                                    div()
                                        .text_size(px(11.))
                                        .text_color(theme.text_muted)
                                        .child(format!("Deleted {date}"))
                                }))
                                .children(self.trash_origins.get(&entry.path).map(|path| {
                                    div()
                                        .text_size(px(10.))
                                        .text_color(theme.text_muted)
                                        .truncate()
                                        .child(format!("From {}", path.display()))
                                })),
                        ),
                )
                .when(self.show_col_ext, |row| {
                    let ext = if entry.is_directory {
                        "—".to_string()
                    } else {
                        entry
                            .path
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("—")
                            .to_string()
                    };
                    row.child(
                        div()
                            .w(px(64.))
                            .px_1()
                            .text_size(px(theme::TEXT_SMALL))
                            .text_color(theme.text_faint)
                            .truncate()
                            .child(ext),
                    )
                })
                .when(self.show_col_permissions, |row| {
                    row.child(
                        div()
                            .w(px(92.))
                            .px_1()
                            .text_size(px(theme::TEXT_SMALL))
                            .text_color(theme.text_faint)
                            .truncate()
                            .child(entry.formatted_permissions()),
                    )
                })
                // Size
                .child(
                    div()
                        .w(px(100.))
                        .text_right()
                        .text_size(px(theme::TEXT_SMALL))
                        .text_color(theme.text_muted)
                        .child(self.display_size(&entry)),
                )
                // Type
                .child(
                    div()
                        .w(px(130.))
                        .px_2()
                        .text_size(px(theme::TEXT_SMALL))
                        .text_color(theme.text_faint)
                        .overflow_hidden()
                        .child(entry.type_description()),
                )
                .when(self.show_col_owner, |row| {
                    row.child(
                        div()
                            .w(px(90.))
                            .px_1()
                            .text_size(px(theme::TEXT_SMALL))
                            .text_color(theme.text_faint)
                            .truncate()
                            .child(entry.owner.clone()),
                    )
                })
                // Modified
                .child(
                    div()
                        .w(px(140.))
                        .text_size(px(theme::TEXT_SMALL))
                        .text_color(theme.text_muted)
                        .child(entry.formatted_modified()),
                )
                .into_any_element()
            })
            .collect()
    }

    fn render_grid_rows(
        &mut self,
        range: std::ops::Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = self.active_theme;
        let cols = self.grid_cols.max(1);
        let card_width = self.zoom;
        let thumb_area_height = (card_width * 0.72).clamp(40., 220.);
        let is_compact = card_width < 95.;
        let text_height = (if is_compact {
            (self.font_size * 1.45).max(20.)
        } else {
            (self.font_size * 2.8).max(40.)
        }) + if self.in_trash() { 18. } else { 0. };
        let card_height = thumb_area_height + text_height + 20.;
        let entries_count = self.filtered_indices.len();
        let show_checks = self.selection.len() > 1;
        let base_label_chars = ((card_width - 12.) / (self.font_size * 0.56))
            .floor()
            .clamp(6., 48.) as usize;

        range
            .map(|row_idx| {
                let start = row_idx * cols;
                let end = (start + cols).min(entries_count);

                div()
                    .id(ElementId::from(format!("grid-row-{}", row_idx)))
                    .w_full()
                    .h(px(card_height + 8.))
                    .px_3()
                    .py_1()
                    .flex()
                    .gap_3()
                    .children((start..end).map(|i| {
                        let entry = &self.entries[self.filtered_indices[i]];
                        let is_selected = self.selection.contains(&entry.path);
                        let keyboard_anchor = self.selected_index == Some(i);
                        let is_renaming =
                            self.path_editing && self.rename_target.as_ref() == Some(&entry.path);
                        let grid_mid_path = entry.path.clone();
                        let grid_is_dir = entry.is_directory;
                        let thumb_path = if self.enable_thumbnails {
                            self.thumbnails.get_thumbnail_path(
                                &entry.path,
                                entry.content_type,
                                entry.size,
                            )
                        } else {
                            None
                        };

                        let grid_group = SharedString::from(format!("grid-g-{i}"));
                        let check_path = entry.path.clone();
                        let is_video =
                            crate::utils::is_video_entry(entry.content_type, &entry.path);
                        let has_thumb = thumb_path.is_some();
                        let max_chars = if is_compact {
                            base_label_chars
                        } else if entry.name.contains(' ') {
                            base_label_chars.saturating_mul(2).saturating_sub(4).max(16)
                        } else {
                            base_label_chars
                        };
                        let display_name = crate::utils::middle_truncate(&entry.name, max_chars);

                        Self::draggable_row(
                            div().id(ElementId::from(format!("grid-card-{}", i))),
                            entry,
                            thumb_path.clone(),
                            theme,
                            cx,
                        )
                        .group(grid_group.clone())
                        .relative()
                        .flex_1()
                        .min_w(px(card_width))
                        .h(px(card_height))
                        .p_2()
                        .gap_1()
                        .rounded(px(RADIUS_ROW))
                        .when(is_selected, |d| d.bg(theme.selection))
                        .when(keyboard_anchor && !is_selected, |d| {
                            d.bg(theme.card_hover)
                        })
                        .hover(move |style| {
                            let style = style.cursor(CursorStyle::Arrow);
                            if is_selected {
                                style
                            } else {
                                style.bg(theme.card_hover)
                            }
                        })
                        .cursor(CursorStyle::ClosedHand)
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_between()
                        .when(show_checks, |card| {
                            card.child(
                                div()
                                    .id(("grid-check", i))
                                    .role(Role::Button)
                                    .aria_label("Toggle selection")
                                    .absolute()
                                    .top(px(6.))
                                    .left(px(6.))
                                    .size(px(18.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if is_selected {
                                        theme.accent
                                    } else {
                                        gpui::rgba(0xffffffaa).into()
                                    })
                                    .bg(if is_selected {
                                        theme.accent
                                    } else {
                                        gpui::rgba(0x00000066).into()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if !this.selection.remove(&check_path) {
                                            this.selection.insert(check_path.clone());
                                        }
                                        this.selected_index = Some(i);
                                        cx.notify();
                                    }))
                                    .when(is_selected, |cb| {
                                        cb.child(icon("check-hi", 11.).text_color(gpui::white()))
                                    }),
                            )
                        })
                        .children(
                            self.git_badge(&entry.path).map(|badge| {
                                div().absolute().top(px(2.)).right(px(2.)).child(badge)
                            }),
                        )
                        .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                            if ev.is_middle_click() && grid_is_dir {
                                this.new_tab(grid_mid_path.clone(), cx);
                            } else if ev.is_secondary() {
                                this.open_context_menu(i, ev.position(), cx);
                            }
                        }))
                        .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                            if ev.click_count() >= 2 {
                                this.selected_index = Some(i);
                                this.open_selected(cx);
                            } else {
                                this.choose(i, ev.modifiers(), cx);
                            }
                        }))
                        // Thumbnail / Icon Area - Fixed height so it NEVER shrinks to 0
                        .child(
                            div()
                                .relative()
                                .h(px(thumb_area_height))
                                .w_full()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .overflow_hidden()
                                .child(match thumb_path {
                                    Some(p) => img(p)
                                        .max_w(px(card_width - 16.))
                                        .max_h(px(thumb_area_height - 4.))
                                        .rounded(px(RADIUS_THUMB))
                                        .into_any_element(),
                                    None => {
                                        if entry.is_directory {
                                            let icon_sz =
                                                (thumb_area_height * 0.90).clamp(28., 180.);
                                            self.folder_visual(entry, icon_sz).unwrap_or_else(
                                                || {
                                                    img(self.folder_icon_asset(&entry.path))
                                                        .size(px(icon_sz))
                                                        .into_any_element()
                                                },
                                            )
                                        } else {
                                            let icon_sz =
                                                (thumb_area_height * 0.85).clamp(26., 160.);
                                            img(SharedString::from(format!(
                                                "{}.svg",
                                                entry.icon_name
                                            )))
                                            .size(px(icon_sz))
                                            .into_any_element()
                                        }
                                    }
                                })
                                .when(is_video && has_thumb, |area| {
                                    area.child(
                                        div()
                                            .absolute()
                                            .bottom(px(6.))
                                            .right(px(10.))
                                            .size(px(22.))
                                            .rounded_full()
                                            .bg(gpui::rgba(0x000000aa))
                                            .border_1()
                                            .border_color(gpui::rgba(0xffffff44))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icon("play", 11.).text_color(gpui::white())),
                                    )
                                }),
                        )
                        // Title & Info Area - Clamped to prevent crushing thumbnail
                        .child(
                            div()
                                .w_full()
                                .h(px(text_height))
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .overflow_hidden()
                                .child(if is_renaming {
                                    div()
                                        .w_full()
                                        .px_1()
                                        .rounded(px(4.))
                                        .bg(theme.search_fill)
                                        .border_1()
                                        .border_color(theme.accent)
                                        .child(self.rename_field.render_contents(
                                            "Name…",
                                            if is_compact {
                                                (self.font_size * 0.85).max(11.)
                                            } else {
                                                (self.font_size * 0.95).max(13.)
                                            },
                                            &theme,
                                        ))
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_size(px(if is_compact {
                                            (self.font_size * 0.85).max(11.)
                                        } else {
                                            (self.font_size * 0.95).max(13.)
                                        }))
                                        .text_color(theme.text_primary)
                                        .text_center()
                                        .when(is_compact, |d| d.truncate().line_clamp(1))
                                        .when(!is_compact, |d| d.line_clamp(2))
                                        .font_weight(if entry.is_directory {
                                            gpui::FontWeight::SEMIBOLD
                                        } else {
                                            gpui::FontWeight::NORMAL
                                        })
                                        .max_w_full()
                                        .overflow_hidden()
                                        .child(display_name)
                                        .into_any_element()
                                })
                                .children(self.comfort.trash_dates.get(&entry.path).map(|date| {
                                    div()
                                        .text_size(px(10.))
                                        .text_color(theme.text_muted)
                                        .child(date.clone())
                                }))
                                .when(!is_compact, |d| {
                                    d.child(
                                        div()
                                            .text_size(px((self.font_size * 0.82).max(11.)))
                                            .text_color(theme.text_faint)
                                            .child(self.display_size(&entry)),
                                    )
                                }),
                        )
                        .into_any_element()
                    }))
                    .children((0..cols.saturating_sub(end - start)).map(|_| {
                        div().flex_1().min_w(px(card_width)).h(px(card_height))
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn render_properties(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> Div {
        let entry = self.properties_entry.as_ref();
        let multi = self.properties_multi_count > 1;
        let path = entry.map_or(self.current_path.as_path(), |entry| entry.path.as_path());
        let name = if multi {
            std::borrow::Cow::Owned(format!("{} selected items", self.properties_multi_count))
        } else {
            path.file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_else(|| path.to_string_lossy())
        };
        let mut details = if multi {
            let total = match &self.properties_size {
                Some(Ok(bytes)) => crate::utils::format_size(*bytes),
                Some(Err(_)) => "Unavailable".into(),
                None => "Calculating…".into(),
            };
            vec![
                (
                    "Selection",
                    format!("{} items", self.properties_multi_count),
                ),
                ("Total size", total),
            ]
        } else {
            vec![(
                "Type",
                entry.map_or_else(|| "Folder".into(), FileEntry::type_description),
            )]
        };
        if !multi && let Some(entry) = entry {
            let size = if entry.is_directory {
                match &self.properties_size {
                    Some(Ok(bytes)) => crate::utils::format_size(*bytes),
                    Some(Err(_)) => "Unavailable".into(),
                    None => "Calculating…".into(),
                }
            } else {
                entry.formatted_size()
            };
            details.push(("Size", size));
            details.push(("Created", crate::utils::format_date(entry.created)));
            details.push(("Modified", entry.formatted_modified()));
            details.push(("Permissions", entry.formatted_permissions()));
            if let Some((user, group)) = &self.properties_owner {
                details.push(("Owner", format!("{user} : {group}")));
            }
            if let Some((target, broken)) = &self.properties_link_target {
                details.push((
                    "Link target",
                    if *broken {
                        format!("{} (Broken symlink)", target.display())
                    } else {
                        target.display().to_string()
                    },
                ));
            }
        }
        details.push((
            "Location",
            if multi {
                self.current_path.to_string_lossy().into_owned()
            } else {
                path.to_string_lossy().into_owned()
            },
        ));
        if self.in_trash() {
            if let Some(original) = self.trash_origins.get(path) {
                details.push(("Original", original.to_string_lossy().into_owned()));
            }
        }
        let path_for_copy = path.to_path_buf();
        let icon_path = entry.map_or_else(
            || "folder-blue.png".into(),
            |entry| {
                if entry.is_directory {
                    self.folder_icon_asset(&entry.path).into()
                } else {
                    format!("{}.svg", entry.icon_name)
                }
            },
        );
        let checksum_path = path.to_owned();
        div()
            .absolute()
            .inset_0()
            .p_4()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000055))
            .child(
                div()
                    .id("properties-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_properties();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("properties-card")
                    .occlude()
                    .w(px(420.))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .rounded(px(14.))
                    .border_1()
                    .border_color(theme.surface_border)
                    .bg(Hsla {
                        a: 1.,
                        ..theme.card
                    })
                    .shadow(theme::floating_panel_shadows(theme))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_between()
                            .px_4()
                            .py_2()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("Properties"),
                            )
                            .child(
                                icon_button("close-properties", "cancel-01", false, true, theme)
                                    .aria_label("Close Properties")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_properties();
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("properties-details")
                            .min_h_0()
                            .overflow_y_scroll()
                            .px_4()
                            .pb_4()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .py_3()
                                    .child(
                                        img(SharedString::from(icon_path))
                                            .size(px(42.))
                                            .flex_shrink_0(),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_size(px(16.))
                                            .text_color(theme.text_primary)
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(name.into_owned()),
                                    ),
                            )
                            .children(details.into_iter().map(|(label, value)| {
                                div()
                                    .border_t_1()
                                    .border_color(theme.surface_border)
                                    .py_2()
                                    .flex()
                                    .items_start()
                                    .gap_3()
                                    .text_size(px(13.))
                                    .child(
                                        div()
                                            .w(px(86.))
                                            .flex_shrink_0()
                                            .text_color(theme.text_muted)
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(theme.text_primary)
                                            .child(value),
                                    )
                            }))
                            .when(entry.is_some_and(|entry| !entry.is_symlink), |content| {
                                content.child(self.render_permissions(
                                    path,
                                    entry.unwrap().permissions,
                                    theme,
                                    cx,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .justify_end()
                            .px_4()
                            .py_2()
                            .border_t_1()
                            .border_color(theme.surface_border)
                            .gap_2()
                            .when(
                                entry.is_some_and(|entry| !entry.is_directory && !entry.is_symlink),
                                |row| {
                                    row.child(
                                        theme_button(
                                            "properties-checksum",
                                            ButtonLook::Secondary,
                                            theme,
                                        )
                                        .child("SHA-256…")
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.open_inspection(
                                                    InspectKind::Checksum,
                                                    Some(checksum_path.clone()),
                                                    cx,
                                                )
                                            }),
                                        ),
                                    )
                                },
                            )
                            .child(
                                theme_button("properties-copy-path", ButtonLook::Secondary, theme)
                                    .child("Copy Path")
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            path_for_copy.to_string_lossy().into_owned(),
                                        ));
                                    })),
                            ),
                    ),
            )
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let win_size = window.viewport_size();
        let cur_w = (win_size.width / px(1.0)).round() as i32;
        let cur_h = (win_size.height / px(1.0)).round() as i32;
        if cur_w > 0 && cur_h > 0 && (cur_w, cur_h) != self.window_size {
            self.window_size = (cur_w, cur_h);
            if let Some(coord) = &mut self.blur_coordinator {
                coord.update_bounds(cur_w, cur_h);
            }
        }

        self.active_theme =
            theme::ThemeColors::resolve(self.theme_mode, window, &self.background_mode);
        let overlay_mask = u16::from(self.comfort.panel.is_some())
            | (u16::from(self.show_settings_modal) << 1)
            | (u16::from(self.tool_dialog.is_some()) << 2)
            | (u16::from(self.show_browser_tools) << 3)
            | (u16::from(self.show_command_palette) << 4)
            | (u16::from(self.show_more_menu) << 5)
            | (u16::from(self.show_filter_menu) << 6)
            | (u16::from(self.show_inspector) << 7)
            | (u16::from(self.context_menu.is_some()) << 8)
            | (u16::from(self.quick_look.is_some()) << 9)
            | (u16::from(self.duplicates.is_some()) << 10)
            | (u16::from(self.inspection.is_some()) << 11)
            | (u16::from(self.power.is_some()) << 12);
        if overlay_mask != self.comfort.overlay_mask {
            self.comfort.overlay_mask = overlay_mask;
            if self.comfort.panel.is_some()
                || self.inspection.is_some()
                || self.power.is_some()
                || self.show_settings_modal
            {
                self.comfort.panel_focus.as_ref().unwrap().focus(window, cx);
            } else {
                self.focus_handle.focus(window, cx);
            }
        }
        if !matches!(self.comfort.panel, Some(Panel::Disk)) {
            self.comfort.storage = None;
        }
        cx.set_reduce_motion(self.comfort.reduced_motion);
        if self.comfort.high_contrast {
            self.active_theme = self.active_theme.with_high_contrast();
        }
        if !self.comfort.halted
            && !self.comfort.queue.is_empty()
            && !self.operation.as_ref().is_some_and(|op| op.busy)
        {
            cx.defer_in(window, |this, window, cx| this.next_transfer(window, cx));
        }

        let theme = self.active_theme;

        if self.appearance_subscription.is_none() {
            self.appearance_subscription =
                Some(cx.observe_window_appearance(window, |this, window, cx| {
                    this.active_theme =
                        theme::ThemeColors::resolve(this.theme_mode, window, &this.background_mode);
                    cx.notify();
                }));
        }

        if self.bounds_subscription.is_none() {
            self.bounds_subscription =
                Some(cx.observe_window_bounds(window, |_this, _window, cx| {
                    cx.notify();
                }));
        }

        let total_items = self.filtered_indices.len();
        let free_space_label = if self.free_space.is_empty() {
            "—".to_string()
        } else {
            format!("{} free", self.free_space)
        };
        let focus_handle = self.focus_handle.clone();

        // Dynamic responsive column calculation across pane width
        let window_width = f32::from(window.viewport_size().width);
        let sidebar_slot = if window_width >= 700. && self.sidebar_visible {
            theme::PANEL_MARGIN
                + theme::SIDEBAR_PANEL_WIDTH
                + theme::PANEL_GAP
                + theme::PANEL_MARGIN
        } else {
            0.
        };
        let pane_width = ((window_width - sidebar_slot - 16.0)
            / if self.other_pane.is_some() { 2. } else { 1. })
        .max(200.0);

        let card_width = self.zoom;
        let gap = 12.0;
        let cols = ((pane_width + gap) / (card_width + gap)).floor().max(1.0) as usize;
        self.grid_cols = cols;

        let toolbar = self.render_header(&theme, cx);
        let sidebar = self.render_sidebar(&theme, cx);
        self.row_bounds.clear();
        let pane = self.render_pane(&theme, cx);
        let pane = if let Some(other) = self.render_other(&theme, cx) {
            let cur_name = self
                .current_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "/".to_string());
            let cur_parent = self
                .current_path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let cur_icon = Self::location_icon(&self.current_path);
            let active = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .border_1()
                .border_color(theme.surface_border)
                .rounded(px(10.))
                .overflow_hidden()
                .child(div().h(px(2.)).w_full().flex_shrink_0().bg(theme.accent))
                .child(
                    div()
                        .h(px(36.))
                        .flex_shrink_0()
                        .px_3()
                        .bg(if theme.is_dark {
                            gpui::rgba(0xffffff08)
                        } else {
                            gpui::rgba(0x00000004)
                        })
                        .border_b_1()
                        .border_color(theme.surface_border)
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon(cur_icon, 14.).text_color(theme.accent))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(cur_name),
                        )
                        .when(!cur_parent.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(theme.text_muted)
                                    .child(cur_parent),
                            )
                        }),
                )
                .child(pane)
                .into_any_element();
            let panes = if self.active_on_right {
                vec![other, active]
            } else {
                vec![active, other]
            };
            div()
                .size_full()
                .flex()
                .gap_2p5()
                .children(panes)
                .into_any_element()
        } else {
            pane
        };

        // Bottom Status Bar
        let status_bar = div()
            .h(px(28.))
            .flex_shrink_0()
            .px_4()
            .bg(if theme.is_dark {
                gpui::rgba(0x00000028)
            } else {
                gpui::rgba(0xffffff38)
            })
            .border_t_1()
            .border_color(theme.surface_border)
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(theme::TEXT_CAPTION))
            .text_color(theme.text_muted)
            .child(format!(
                "{} items · {} selected",
                total_items,
                self.selection.len()
            ))
            .when_some(self.status_message.clone(), |bar, message| {
                bar.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px_3()
                        .truncate()
                        .text_color(gpui::rgb(0xff453a))
                        .child(message),
                )
            })
            .child(free_space_label);

        let content_panel =
            Self::drop_target(div().id("file-drop-area"), self.current_path.clone(), cx)
                .flex_1()
                .min_w_0()
                .h_full()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .when_some(self.config_warning.clone(), |d, warning| {
                    d.child(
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
                            .child(div().flex_1().min_w_0().child(warning))
                            .child(
                                theme_button("dismiss-config-warning", ButtonLook::Ghost, &theme)
                                    .child("Dismiss")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.config_warning = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                })
                .children(self.render_journal_banner(&theme, cx))
                .when(self.has_active_filters(), |d| {
                    d.child(self.render_active_filters_bar(&theme, cx))
                })
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_row()
                        .overflow_hidden()
                        .child(pane),
                )
                .children(self.render_terminal_drawer(&theme, cx))
                .child(status_bar)
                .on_aux_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    if event.is_secondary()
                        && !this
                            .row_bounds
                            .values()
                            .flatten()
                            .any(|bounds| bounds.contains(&event.position()))
                    {
                        this.context_menu = None;
                        this.popover_epoch = this.popover_epoch.wrapping_add(1);
                        this.folder_menu = Some(event.position());
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                        this.focus_handle.focus(window, cx);
                        if this
                            .row_bounds
                            .values()
                            .flatten()
                            .any(|bounds| bounds.contains(&event.position))
                        {
                            return;
                        }
                        if this
                            .other_bounds
                            .is_some_and(|bounds| bounds.contains(&event.position))
                        {
                            this.activate_other(cx);
                        }
                        if !event.modifiers.control {
                            this.selection.clear();
                        }
                        this.selection_box_base = this.selection.clone();
                        this.selected_index = None;
                        this.selection_box = Some((event.position, event.position));
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    let Some((start, _)) = this.selection_box else {
                        return;
                    };
                    if event.pressed_button != Some(MouseButton::Left) {
                        this.selection_box = None;
                        return;
                    }
                    let end = event.position;
                    let bounds = gpui::Bounds::from_corners(
                        gpui::point(start.x.min(end.x), start.y.min(end.y)),
                        gpui::point(start.x.max(end.x), start.y.max(end.y)),
                    );
                    this.selection = this.selection_box_base.clone();
                    for (path, item) in &this.row_bounds {
                        if item.iter().any(|item| bounds.intersects(item)) {
                            this.selection.insert(path.clone());
                        }
                    }
                    this.selected_index = this
                        .filtered_indices
                        .iter()
                        .position(|&i| this.selection.contains(&this.entries[i].path));
                    this.selection_box = Some((start, end));
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.selection_box = None;
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.selection_box = None;
                        cx.notify();
                    }),
                )
                .on_drag_move(cx.listener(
                    |this, _: &gpui::DragMoveEvent<DraggedFile>, window, cx| {
                        this.start_drag_scroll(window, cx);
                    },
                ))
                .on_drag_move(cx.listener(
                    |this, _: &gpui::DragMoveEvent<gpui::ExternalPaths>, window, cx| {
                        this.start_drag_scroll(window, cx);
                    },
                ));

        // Keyboard & Scroll wheel handlers (Ctrl+Scroll for zooming)
        div()
            .id("shark-window-root")
            .relative()
            .font_family("SF Pro Text")
            .track_focus(&focus_handle)
            .size_full()
            .bg(theme.canvas)
            .rounded(px(16.))
            .border_1()
            .border_color(theme.surface_border)
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
                this.schedule_session_save(cx);
                if ev.modifiers.control {
                    cx.stop_propagation();
                    let delta = match ev.delta {
                        gpui::ScrollDelta::Lines(l) => l.y,
                        gpui::ScrollDelta::Pixels(p) => f32::from(p.y) / 20.,
                    };
                    if delta > 0. {
                        this.zoom_in(cx);
                    } else if delta < 0. {
                        this.zoom_out(cx);
                    }
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.scrollbar_drag.is_some() {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.move_scrollbar(event.position, cx);
                    } else {
                        this.scrollbar_drag = None;
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.scrollbar_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.compact_sidebar && ev.keystroke.key == "escape" {
                    this.compact_sidebar = false;
                    cx.notify();
                    return;
                }
                if this.path_editing && this.rename_target.is_none() && ev.keystroke.key == "tab" {
                    if let Some(path) = this.completions.first() {
                        this.path_input_text = format!("{}/", path.display());
                        this.path_select_all = false;
                    }
                    this.request_completions(cx);
                    cx.notify();
                    return;
                }
                if ev.keystroke.key == "tab"
                    && !ev.keystroke.modifiers.control
                    && this.tool_dialog.is_none()
                    && this.server_input.is_none()
                    && this.comfort.capture.is_none()
                {
                    if ev.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    if this.comfort.panel.is_some()
                        || this.inspection.is_some()
                        || this.power.is_some()
                        || this.show_settings_modal
                    {
                        let panel = this.comfort.panel_focus.as_ref().unwrap();
                        let first = window.focused(cx);
                        while !panel.contains_focused(window, cx) {
                            if ev.keystroke.modifiers.shift {
                                window.focus_prev(cx);
                            } else {
                                window.focus_next(cx);
                            }
                            if window.focused(cx) == first {
                                panel.focus(window, cx);
                                break;
                            }
                        }
                    }
                    cx.stop_propagation();
                    return;
                }
                if matches!(ev.keystroke.key.as_str(), "enter" | "space")
                    && !this.focus_handle.is_focused(window)
                    && !this
                        .comfort
                        .panel_focus
                        .as_ref()
                        .is_some_and(|focus| focus.is_focused(window))
                    && !this.path_editing
                    && this.tool_dialog.is_none()
                    && this.server_input.is_none()
                    && this.comfort.capture.is_none()
                {
                    return;
                }
                if this.power_keys(ev, cx)
                    || this.inspection_keys(ev, cx)
                    || this.comfort_keys(ev, cx)
                {
                    return;
                }
                let mut mapped = ev.keystroke.clone();
                let browsing = !this.path_editing
                    && this.tool_dialog.is_none()
                    && !this.show_command_palette
                    && !this.show_settings_modal
                    && this.context_menu.is_none()
                    && this.server_input.is_none();
                if browsing {
                    let actual = ev.keystroke.unparse();
                    if let Some((_, default)) = comfort::SHORTCUTS.iter().find(|(name, default)| {
                        this.comfort
                            .shortcuts
                            .get(*name)
                            .map(String::as_str)
                            .unwrap_or(default)
                            == actual
                    }) {
                        mapped = gpui::Keystroke::parse(default).unwrap();
                    } else if comfort::SHORTCUTS.iter().any(|(name, default)| {
                        *default == actual && this.comfort.shortcuts.contains_key(*name)
                    }) {
                        return;
                    }
                }
                let key = mapped.key.as_str();
                let modifiers = mapped.modifiers;

                if key == "escape" && cx.stop_active_drag(window) {
                    this.drag_hover = None;
                    this.drag_scroll = None;
                    return;
                }

                if this.tool_dialog.is_some() {
                    match key {
                        "escape" => this.tool_dialog = None,
                        "enter" => this.apply_tool(false, window, cx),
                        "tab" => {
                            let dialog = this.tool_dialog.as_mut().unwrap();
                            if !dialog.fields.is_empty() {
                                dialog.focused = (dialog.focused + 1) % dialog.fields.len();
                            }
                        }
                        "backspace" => {
                            let dialog = this.tool_dialog.as_mut().unwrap();
                            if !dialog.fields.is_empty() {
                                dialog.fields[dialog.focused].pop();
                            }
                        }
                        "v" if modifiers.control => {
                            if let Some(text) =
                                cx.read_from_clipboard().and_then(|item| item.text())
                            {
                                let dialog = this.tool_dialog.as_mut().unwrap();
                                if !dialog.fields.is_empty() {
                                    dialog.fields[dialog.focused].push_str(&text);
                                }
                            }
                        }
                        _ => {
                            if !modifiers.control && !modifiers.alt {
                                if let Some(text) = ev.keystroke.key_char.as_deref() {
                                    let dialog = this.tool_dialog.as_mut().unwrap();
                                    if !dialog.fields.is_empty() {
                                        dialog.fields[dialog.focused].push_str(text);
                                    }
                                }
                            }
                        }
                    }
                    cx.notify();
                    return;
                }
                if this.duplicates.is_some() {
                    if key == "escape" {
                        this.duplicates = None;
                        cx.notify();
                    }
                    return;
                }

                if this.show_inspector {
                    if key == "escape" {
                        this.close_properties();
                        cx.notify();
                    }
                    return;
                }
                if this.context_menu.is_some() {
                    if key == "escape" {
                        this.context_menu = None;
                        cx.notify();
                    }
                    return;
                }

                if this.show_settings_modal
                    || this.show_more_menu
                    || this.show_filter_menu
                    || this.show_browser_tools
                {
                    if key == "escape" {
                        this.show_settings_modal = false;
                        this.show_browser_tools = false;
                        this.show_more_menu = false;
                        this.show_filter_menu = false;
                        cx.notify();
                    }
                    return;
                }

                if this.server_input.is_some() {
                    match key {
                        "escape" => {
                            this.server_input = None;
                            this.server_password.clear();
                        }
                        "enter" => this.connect_server(window, cx),
                        "tab" => this.server_password_focus = !this.server_password_focus,
                        "backspace" => {
                            if this.server_password_focus {
                                this.server_password.pop();
                            } else {
                                this.server_input.as_mut().unwrap().pop();
                            }
                        }
                        "v" if modifiers.control && !this.server_password_focus => {
                            if let Some(text) =
                                cx.read_from_clipboard().and_then(|item| item.text())
                            {
                                this.server_input = Some(text.trim().into());
                            }
                        }
                        _ => {
                            if !modifiers.control && !modifiers.alt {
                                if let Some(text) = ev.keystroke.key_char.as_deref() {
                                    if this.server_password_focus {
                                        this.server_password.push_str(text);
                                    } else {
                                        this.server_input.as_mut().unwrap().push_str(text);
                                    }
                                }
                            }
                        }
                    }
                    cx.notify();
                    return;
                }
                if this.quick_look.is_some() {
                    match key {
                        "escape" | "space" => {
                            this.quick_look = None;
                            cx.notify();
                        }
                        "left" => this.step_quick_look(-1, cx),
                        "right" => this.step_quick_look(1, cx),
                        _ => {}
                    }
                    return;
                }
                if this.tag_manager_handle_key(ev, cx) {
                    return;
                }
                if this.terminal_handle_key(ev, cx) {
                    return;
                }
                // 0. Command Palette Mode (must run before global tab/split/undo shortcuts)
                if this.show_command_palette {
                    let items = this.get_palette_items();
                    match key {
                        "escape" => {
                            this.close_command_palette(cx);
                        }
                        "enter" => {
                            if !items.is_empty() {
                                let idx = this
                                    .command_palette_selected
                                    .min(items.len().saturating_sub(1));
                                let action = items[idx].action.clone();
                                this.execute_palette_action(action, cx);
                            }
                        }
                        "up" => {
                            if !items.is_empty() {
                                let prev = if this.command_palette_selected == 0 {
                                    items.len().saturating_sub(1)
                                } else {
                                    this.command_palette_selected - 1
                                };
                                this.command_palette_selected = prev;
                                cx.notify();
                            }
                        }
                        "down" => {
                            if !items.is_empty() {
                                let next = (this.command_palette_selected + 1) % items.len();
                                this.command_palette_selected = next;
                                cx.notify();
                            }
                        }
                        "backspace" => {
                            let mut q = this.command_palette_query.clone();
                            q.pop();
                            this.update_command_palette_query(q, cx);
                        }
                        _ => {
                            if modifiers.control {
                                match key {
                                    "v" => {
                                        if let Some(text) =
                                            cx.read_from_clipboard().and_then(|item| item.text())
                                        {
                                            let cleaned: String = text
                                                .chars()
                                                .filter(|c| !matches!(c, '\r' | '\n'))
                                                .collect();
                                            if !cleaned.is_empty() {
                                                let mut q = this.command_palette_query.clone();
                                                q.push_str(&cleaned);
                                                this.update_command_palette_query(q, cx);
                                            }
                                        }
                                    }
                                    "n" => {
                                        this.execute_palette_action(PaletteAction::NewFolder, cx);
                                        return;
                                    }
                                    "h" => {
                                        this.execute_palette_action(
                                            PaletteAction::ToggleHidden,
                                            cx,
                                        );
                                        return;
                                    }
                                    "i" => {
                                        this.execute_palette_action(
                                            PaletteAction::ToggleInspector,
                                            cx,
                                        );
                                        return;
                                    }
                                    "t" => {
                                        this.execute_palette_action(
                                            PaletteAction::OpenTerminal,
                                            cx,
                                        );
                                        return;
                                    }
                                    "," => {
                                        this.execute_palette_action(
                                            PaletteAction::OpenSettings,
                                            cx,
                                        );
                                        return;
                                    }
                                    "r" => {
                                        this.execute_palette_action(PaletteAction::Refresh, cx);
                                        return;
                                    }
                                    _ => {}
                                }
                            } else if !modifiers.platform && !modifiers.alt {
                                let mut q = this.command_palette_query.clone();
                                if let Some(ch) = &ev.keystroke.key_char {
                                    q.push_str(ch);
                                    this.update_command_palette_query(q, cx);
                                } else if key.chars().count() == 1 {
                                    q.push_str(key);
                                    this.update_command_palette_query(q, cx);
                                }
                            }
                        }
                    }
                    return;
                }
                if !this.path_editing && modifiers.control {
                    match key {
                        "d" if modifiers.shift => {
                            this.duplicate_selected(window, cx);
                            return;
                        }
                        "d" => {
                            this.toggle_split(cx);
                            return;
                        }
                        "n" if !modifiers.shift => {
                            this.open_new_window(this.current_path.clone(), cx);
                            return;
                        }
                        "h" if modifiers.shift => {
                            this.open_tool(ToolKind::Search, cx);
                            return;
                        }
                        "t" => {
                            this.new_tab(this.current_path.clone(), cx);
                            return;
                        }
                        "w" => {
                            this.close_tab(this.active_tab, cx);
                            return;
                        }
                        "tab" => {
                            let next = if modifiers.shift {
                                (this.active_tab + this.tabs.len() - 1) % this.tabs.len()
                            } else {
                                (this.active_tab + 1) % this.tabs.len()
                            };
                            this.switch_tab(next, cx);
                            return;
                        }
                        "z" => {
                            if modifiers.shift {
                                this.redo_last(window, cx);
                            } else {
                                this.undo_last(window, cx);
                            }
                            return;
                        }
                        _ => {}
                    }
                }

                // Global Shortcuts
                if modifiers.control && (key == "k" || key == "p" || key == "f")
                    || (key == "/" && !this.path_editing)
                {
                    this.open_command_palette(None, cx);
                    return;
                }
                if modifiers.control && key == "l" {
                    this.focus_handle.focus(window, cx);
                    this.path_editing = true;
                    this.path_select_all = false;
                    this.rename_target = None;
                    let text = this.current_path.to_string_lossy().to_string();
                    this.path_input_text = text.clone();
                    this.path_field.set_text(text);
                    this.path_field.select_all();
                    this.request_completions(cx);
                    cx.notify();
                    return;
                }
                if modifiers.control && key == "h" {
                    this.toggle_hidden(cx);
                    return;
                }
                if modifiers.control && modifiers.shift && key == "b" {
                    if this.window_size.0 < 700 {
                        this.compact_sidebar = !this.compact_sidebar;
                    } else {
                        this.sidebar_visible = !this.sidebar_visible;
                    }
                    cx.notify();
                    return;
                }
                if modifiers.control && modifiers.alt && key == "s" {
                    this.popover_epoch = this.popover_epoch.wrapping_add(1);
                    this.settings_page = 0;
                    this.show_settings_modal = true;
                    cx.notify();
                    return;
                }
                if (modifiers.alt && key == "up") || (key == "backspace" && !this.path_editing) {
                    this.go_up(cx);
                    return;
                }
                if modifiers.alt && key == "left" {
                    this.go_back(cx);
                    return;
                }
                if modifiers.alt && key == "right" {
                    this.go_forward(cx);
                    return;
                }

                // 1. Path URL & Inline Rename Editing Mode
                if this.path_editing {
                    match key {
                        "escape" => {
                            this.path_editing = false;
                            this.rename_target = None;
                            cx.notify();
                        }
                        "enter" => {
                            this.path_input_text = if this.rename_target.is_some() {
                                this.rename_field.text.clone()
                            } else {
                                this.path_field.text.clone()
                            };
                            this.commit_path_input(window, cx);
                        }
                        _ => {
                            let is_rename = this.rename_target.is_some();
                            let field = if is_rename {
                                &mut this.rename_field
                            } else {
                                &mut this.path_field
                            };
                            let mut to_copy = None;
                            let handled = field.handle_key(
                                key,
                                ev.keystroke.key_char.as_deref(),
                                modifiers,
                                || cx.read_from_clipboard().and_then(|item| item.text()),
                                |text| to_copy = Some(text),
                            );
                            if let Some(text) = to_copy {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                            }
                            if handled {
                                this.path_input_text = field.text.clone();
                                if !is_rename {
                                    this.request_completions(cx);
                                }
                                cx.notify();
                            }
                        }
                    }
                    return;
                }

                // 2. Normal File View Mode
                match key {
                    "up" | "down" | "home" | "end" => this.select_with_keys(key, modifiers, cx),
                    "left" | "right" if this.view_mode == ViewMode::Grid => {
                        this.select_with_keys(key, modifiers, cx)
                    }
                    "delete" if modifiers.shift => {
                        this.delete_selected_permanently(window, cx);
                    }
                    "delete" => {
                        if this.in_trash() {
                            this.delete_selected_permanently(window, cx);
                        } else {
                            this.trash_selected(window, cx);
                        }
                    }
                    "f2" if this.selection.len() > 1 => this.open_tool(ToolKind::Rename, cx),
                    "f2" => {
                        if let Some(path) = this
                            .selected_index
                            .and_then(|i| this.entry_at(i))
                            .map(|e| e.path.clone())
                        {
                            this.begin_rename(path, window, cx);
                        }
                    }
                    "a" if modifiers.control => {
                        this.selection = this
                            .filtered_indices
                            .iter()
                            .map(|&i| this.entries[i].path.clone())
                            .collect();
                        this.selected_index = (!this.filtered_indices.is_empty()).then_some(0);
                        cx.notify();
                    }
                    "c" | "x" if modifiers.control => {
                        this.copy_selection(key == "x", cx);
                    }
                    "v" if modifiers.control => {
                        this.paste_selection(window, cx);
                    }
                    "space" => this.open_quick_look(cx),
                    "r" if modifiers.control => this.refresh(cx),
                    "n" if modifiers.control && modifiers.shift => this.create_new_folder(cx),
                    "i" if modifiers.control => this.toggle_inspector(cx),
                    "enter" => {
                        this.open_selected(cx);
                    }
                    "escape" => {
                        this.selected_index = None;
                        this.selection.clear();
                        this.show_settings_modal = false;
                        this.show_filter_menu = false;
                        this.show_more_menu = false;
                        this.close_command_palette(cx);
                        this.search_query.clear();
                        if this.extended_search.is_some() {
                            this.refresh(cx);
                        }
                        this.sort_and_filter();
                        cx.notify();
                    }
                    _ => {
                        // Type-to-search anywhere in the window
                        if !modifiers.control && !modifiers.platform && !modifiers.alt {
                            if let Some(ch) = &ev.keystroke.key_char {
                                if !ch.trim().is_empty() {
                                    this.open_command_palette(Some(ch), cx);
                                }
                            } else if key.chars().count() == 1 && !key.trim().is_empty() {
                                this.open_command_palette(Some(key), cx);
                            }
                        }
                    }
                }
            }))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_row()
                    .p_2()
                    .overflow_hidden()
                        .when(self.window_size.0 >= 700, |body| {
                            let total_width = theme::SIDEBAR_PANEL_WIDTH + theme::PANEL_GAP;
                            let target_width = if self.sidebar_visible {
                                total_width
                            } else {
                                0.
                            };
                            body.child(
                                div()
                                    .id("sidebar-width-shell")
                                    .h_full()
                                    .flex_shrink_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .w(px(theme::SIDEBAR_PANEL_WIDTH))
                                            .h_full()
                                            .mr(px(theme::PANEL_GAP))
                                            .child(sidebar),
                                    )
                                    .with_spring(
                                        "sidebar-width-spring",
                                        gpui::SpringAnimation::new(gpui::SpringConfig::new(
                                            260.0, 30.0, 0.92,
                                        ))
                                        .to(target_width),
                                        move |shell, width| {
                                            let progress = (width / total_width).clamp(0., 1.);
                                            shell.w(px(total_width * progress)).opacity(progress)
                                        },
                                    ),
                            )
                        })
                    .child(
                        div()
                            .id("main-pane-shift-shell")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .with_spring(
                                "files-shift-spring",
                                gpui::SpringAnimation::new(gpui::SpringConfig::new(
                                    260.0, 30.0, 0.92,
                                ))
                                .to(if self.sidebar_visible { 0. } else { 1. }),
                                |pane, progress| {
                                    let p = progress.clamp(0., 1.);
                                    pane.ml(px((1. - p) * 2.))
                                },
                            )
                            .child(toolbar)
                            .when(self.tabs.len() > 1, |panel| {
                                panel.child(self.render_tabs(&theme, cx))
                            })
                            .when(self.in_trash(), |panel| {
                                panel.child(
                                    div()
                                        .h(px(38.))
                                        .flex_shrink_0()
                                        .px_3()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            theme_button(
                                                "restore-trash",
                                                ButtonLook::Secondary,
                                                &theme,
                                            )
                                            .gap_1p5()
                                            .child(icon("rotate-ccw", 13.).text_color(theme.text_muted))
                                            .child("Restore Selected")
                                            .on_click(
                                                cx.listener(|this, _, window, cx| {
                                                    this.restore_selected(window, cx)
                                                }),
                                            ),
                                        )
                                        .child(
                                            theme_button(
                                                "empty-trash",
                                                ButtonLook::Secondary,
                                                &theme,
                                            )
                                            .gap_1p5()
                                            .text_color(theme::danger())
                                            .child(icon("trash", 13.).text_color(theme::danger()))
                                            .child("Empty Trash…")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.empty_trash(window, cx)
                                            })),
                                        ),
                                )
                            })
                            .child(content_panel),
                    ),
            )
            .child({
                let selection_box = self.selection_box;
                gpui::canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        if let Some((start, end)) = selection_box {
                            let bounds = gpui::Bounds::from_corners(
                                gpui::point(start.x.min(end.x), start.y.min(end.y)),
                                gpui::point(start.x.max(end.x), start.y.max(end.y)),
                            );
                            let fill = if theme.is_dark {
                                gpui::rgba(0xffffff1a)
                            } else {
                                gpui::rgba(0x00000014)
                            };
                            window.paint_quad(gpui::fill(bounds, fill));
                        }
                    },
                )
                .absolute()
                .inset_0()
            })
            .when(self.window_size.0 < 700 && self.compact_sidebar, |root| {
                root.child(
                    div()
                        .id("locations-backdrop")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(gpui::rgba(0x00000044))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.compact_sidebar = false;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .id("locations-drawer")
                                .absolute()
                                .top(px(100.))
                                .left(px(8.))
                                .bottom(px(8.))
                                .on_click(|_, _, cx| cx.stop_propagation())
                                .child(self.render_sidebar(&theme, cx).bg(Hsla {
                                    a: 1.,
                                    ..theme.sidebar
                                })),
                        ),
                )
            })
            .children(self.render_completions(&theme, cx))
            .children(self.render_tool_menu(&theme, cx))
            .children(self.render_tool_dialog(&theme, cx))
            .children(self.render_duplicates(&theme, cx))
            .children(self.render_operation(&theme, cx))
            .children(self.render_comfort(&theme, cx))
            .children(self.render_inspection(&theme, cx))
            .children(self.render_power(&theme, cx))
            .children(self.render_quick_look(&theme, cx))
            .children(self.render_tag_manager(&theme, cx))
            .children(self.render_server(&theme, cx))
            .children(self.render_context_menu(window, cx))
            .children(self.render_folder_menu(window, cx))
            .when(self.show_filter_menu, |d| {
                d.child(self.render_filter_popover(&theme, cx))
            })
            .when(self.show_more_menu, |d| {
                d.child(self.render_more_menu(&theme, cx))
            })
            .when(self.show_settings_modal, |d| {
                d.child(self.render_settings_modal(&theme, cx))
            })
            .when(self.show_command_palette, |d| {
                d.child(self.render_command_palette(&theme, cx))
            })
            .when(self.show_inspector, |d| {
                d.child(self.render_properties(&theme, cx))
            })
            .when(
                !matches!(self.update, Update::Idle | Update::Current),
                |d| {
                    let bottom_offset = if self.operation.is_some() { 150. } else { 16. };
                    d.child(
                        div()
                            .absolute()
                            .left(px(18.))
                            .bottom(px(bottom_offset))
                            .max_w(px(370.))
                            .px_3()
                            .py_2()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(theme.surface_border)
                            .bg(Hsla {
                                a: 1.,
                                ..theme.card
                            })
                            .shadow(theme::floating_panel_shadows(&theme))
                            .text_size(px(12.))
                            .text_color(theme.text_primary)
                            .child(self.update.status()),
                    )
                },
            )
            // 8 edge / corner interactive resize handles for Wayland/X11
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(
                        div()
                            .id("edge-top")
                            .absolute()
                            .top_0()
                            .left(px(14.))
                            .right(px(14.))
                            .h(px(6.))
                            .cursor(CursorStyle::ResizeUpDown)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_resize(ResizeEdge::Top);
                            }),
                    )
                    .child(
                        div()
                            .id("edge-bottom")
                            .absolute()
                            .bottom_0()
                            .left(px(14.))
                            .right(px(14.))
                            .h(px(6.))
                            .cursor(CursorStyle::ResizeUpDown)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_resize(ResizeEdge::Bottom);
                            }),
                    )
                    .child(
                        div()
                            .id("edge-left")
                            .absolute()
                            .left_0()
                            .top(px(14.))
                            .bottom(px(14.))
                            .w(px(6.))
                            .cursor(CursorStyle::ResizeLeftRight)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_resize(ResizeEdge::Left);
                            }),
                    )
                    .child(
                        div()
                            .id("edge-right")
                            .absolute()
                            .right_0()
                            .top(px(14.))
                            .bottom(px(14.))
                            .w(px(6.))
                            .cursor(CursorStyle::ResizeLeftRight)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_resize(ResizeEdge::Right);
                            }),
                    )
                    .child(
                        div()
                            .id("corner-top-left")
                            .absolute()
                            .top_0()
                            .left_0()
                            .size(px(14.))
                            .cursor(CursorStyle::ResizeUpRightDownLeft)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_resize(ResizeEdge::TopLeft);
                            }),
                    )
                    .child(
                        div()
                            .id("corner-top-right")
                            .absolute()
                            .top_0()
                            .right_0()
                            .size(px(14.))
                            .cursor(CursorStyle::ResizeUpLeftDownRight)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_resize(ResizeEdge::TopRight);
                            }),
                    )
                    .child(
                        div()
                            .id("corner-bottom-left")
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .size(px(14.))
                            .cursor(CursorStyle::ResizeUpLeftDownRight)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_resize(ResizeEdge::BottomLeft);
                            }),
                    )
                    .child(
                        div()
                            .id("corner-bottom-right")
                            .absolute()
                            .bottom_0()
                            .right_0()
                            .size(px(14.))
                            .cursor(CursorStyle::ResizeUpRightDownLeft)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_resize(ResizeEdge::BottomRight);
                            }),
                    ),
            )
    }
}
