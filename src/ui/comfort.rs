//! Everyday browsing preferences and desktop controls.
use super::*;
use crate::filesystem::applications::{self, Application};
use std::collections::{BTreeMap, VecDeque};

pub(super) const SHORTCUTS: &[(&str, &str)] = &[
    ("Search", "ctrl-f"),
    ("Location", "ctrl-l"),
    ("Toggle Sidebar", "ctrl-shift-b"),
    ("Settings", "ctrl-alt-s"),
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
    ("Redo", "ctrl-shift-z"),
    ("Quick Look", "space"),
];

const SHORTCUT_GROUPS: &[(&str, &[&str])] = &[
    ("Navigation", &["Search", "Location", "Toggle Sidebar", "Back", "Forward", "Parent folder", "Refresh"]),
    ("App", &["Settings"]),
    ("Files", &["Copy", "Cut", "Paste", "Select all", "New folder", "Rename", "Trash", "Delete permanently", "Properties", "Undo", "Redo"]),
    ("View & tabs", &["Hidden files", "New tab", "Close tab", "Next tab", "Previous tab", "Split view", "Search filters", "Quick Look"]),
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
}
#[derive(Default)]
pub(super) struct Comfort {
    pub panel: Option<Panel>,
    pub storage: Option<storage::StorageState>,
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
        let shortcuts = self.comfort.shortcuts.clone();
        let reduced_motion = self.comfort.reduced_motion;
        let high_contrast = self.comfort.high_contrast;
        crate::config::Config::update(|config| {
            config.shortcuts = shortcuts;
            config.reduced_motion = reduced_motion;
            config.high_contrast = high_contrast;
        });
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
        let shortcuts = self.show_settings_modal && self.settings_page == 4;
        if self.comfort.panel.is_none() && !shortcuts {
            return false;
        }
        let key = ev.keystroke.key.as_str();
        if key == "escape" {
            if self.comfort.capture.take().is_some() {
                self.comfort.error = None;
            } else {
                self.comfort.panel = None;
                if shortcuts {self.show_settings_modal=false;}
            }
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
        } else if shortcuts {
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
    pub(super) fn render_shortcut_settings(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> Div {
        let query=self.comfort.query.to_lowercase();
        let mut list=div().id("shortcut-list").track_scroll(&self.shortcut_scroll).pr_6().min_h_0().max_h(px((self.window_size.1 as f32 - 310.).clamp(120., 280.))).overflow_y_scroll().flex().flex_col().gap_1();
        let mut count=0;
        for (heading, commands) in SHORTCUT_GROUPS {
            let commands=commands.iter().copied().filter(|name|name.to_lowercase().contains(&query)).collect::<Vec<_>>();
            if commands.is_empty(){continue;}
            list=list.child(div().mt_3().mb_1().px_2().text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(theme.text_muted).child(*heading));
            for name in commands {
                let index=SHORTCUTS.iter().position(|(key,_)|*key==name).unwrap();
                let default=SHORTCUTS[index].1;
                let value=self.comfort.shortcuts.get(name).map(String::as_str).unwrap_or(default);
                let recording=self.comfort.capture.as_deref()==Some(name);
                let modified=value!=default;
                count+=1;
                let keys=value.split('-').map(|key|match key {"ctrl"=>"Ctrl".into(),"alt"=>"Alt".into(),"shift"=>"Shift".into(),"super"=>"Super".into(),"left"=>"←".into(),"right"=>"→".into(),"up"=>"↑".into(),"down"=>"↓".into(),"space"=>"Space".into(),"delete"=>"Delete".into(),other=>other.to_uppercase()}).collect::<Vec<String>>();
                let mut binding=theme_button(("shortcut", index),ButtonLook::Ghost,theme).min_w(px(if self.window_size.0<560 {134.}else{174.})).h(px(32.)).rounded(px(6.)).justify_end().gap_1()
                    .aria_label(format!("Change {name} shortcut"))
                    .on_click(cx.listener(move|this,_,window,cx|{this.comfort.capture=Some(name.to_owned());this.comfort.error=None;this.comfort.panel_focus.as_ref().unwrap().focus(window,cx);cx.notify();}));
                if recording {binding=binding.bg(theme.selection).child(div().text_size(px(12.)).text_color(theme.text_primary).child("Press new keys…"));}
                else {for key in keys {binding=binding.child(div().min_w(px(24.)).h(px(24.)).px_1().rounded(px(5.)).bg(theme.search_fill).flex().items_center().justify_center().text_size(px(12.)).text_color(theme.text_primary).child(key));}}
                let mut row=div().min_h(px(40.)).px_2().flex().when(self.window_size.0<560,|row|row.flex_wrap().py_1()).items_center().gap_2().rounded(px(6.)).hover(|s|s.bg(theme.button_hover))
                    .child(div().flex_1().min_w_0().when(self.window_size.0<560,|label|label.flex_none().w_full()).text_size(px(13.)).text_color(theme.text_primary).child(name)).child(binding);
                if recording {row=row.child(theme_button(("cancel-binding",index),ButtonLook::Ghost,theme).w(px(56.)).rounded(px(6.)).child("Cancel").on_click(cx.listener(|this,_,_,cx|{this.comfort.capture=None;this.comfort.error=None;cx.notify();})));}
                else if modified {row=row.child(theme_button(("reset-binding",index),ButtonLook::Ghost,theme).w(px(56.)).rounded(px(6.)).child("Reset").on_click(cx.listener(move|this,_,_,cx|{
                    if let Some((other,_))=SHORTCUTS.iter().find(|(other,key)|*other!=name && this.comfort.shortcuts.get(*other).map(String::as_str).unwrap_or(key)==default){this.comfort.capture=Some(name.to_owned());this.comfort.error=Some(format!("Default key is assigned to {other}. Choose another shortcut."));}
                    else {this.comfort.shortcuts.remove(name);this.comfort.capture=None;this.comfort.error=None;this.save_comfort();}cx.notify();
                })));} else {row=row.child(div().w(px(56.)));}
                list=list.child(row);
                if recording {if let Some(error)=&self.comfort.error{list=list.child(div().px_2().text_size(px(12.)).text_color(theme.text_primary).child(error.clone()));}}
            }
        }
        if count==0 {list=list.child(div().py_6().px_2().text_size(px(13.)).text_color(theme.text_muted).child("No shortcuts match your search."));}
        div().flex_none().flex().flex_col().gap_3()
            .child(div().id("shortcut-filter").role(gpui::Role::TextInput).aria_label("Find a shortcut").cursor_text().min_h(px(36.)).px_3().rounded(px(9.)).bg(theme.search_fill).hover(|style|style.bg(theme.button_hover)).flex().items_center().gap_2()
                .on_click(cx.listener(|this,_,window,cx|{this.comfort.capture=None;this.comfort.error=None;this.comfort.panel_focus.as_ref().unwrap().focus(window,cx);cx.notify();}))
                .child(icon("search",14.).text_color(theme.text_muted))
                .child(div().flex_1().flex().items_center().gap(px(1.)).text_size(px(13.)).text_color(if self.comfort.query.is_empty(){theme.text_muted}else{theme.text_primary}).child(if self.comfort.query.is_empty(){"Find a shortcut…".to_owned()}else{self.comfort.query.clone()}).when(self.comfort.capture.is_none(),|row|row.child(div().w(px(1.5)).h(px(15.)).rounded_full().bg(theme.text_primary))))
                .when(!self.comfort.query.is_empty(), |row|row.child(icon_button("clear-shortcut-search","cancel-01",false,true, theme).aria_label("Clear shortcut search").on_click(cx.listener(|this,_,_,cx|{this.comfort.query.clear();cx.notify();})))))
            .child(self.scroll_region("shortcut-rail",list.into_any_element(),self.shortcut_scroll.clone(),theme,cx))
            .child(div().flex().items_center().gap_3().child(div().flex_1().text_size(px(12.)).text_color(theme.text_muted).child("Click a key to edit. Changes save automatically."))
                .child(theme_button("reset-shortcuts",ButtonLook::Ghost,theme).rounded(px(6.)).child("Reset All").on_click(cx.listener(|this,_,_,cx|{this.comfort.shortcuts.clear();this.comfort.capture=None;this.comfort.error=None;this.save_comfort();cx.notify();}))))
    }
    pub(super) fn render_comfort_settings(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .rounded(px(12.))
            .bg(theme.card)
            .border_1()
            .border_color(theme.surface_border)
            .overflow_hidden()
            .child(theme::settings_row(
                "Reduce motion",
                "Use simpler transitions across the interface",
                theme::toggle_switch("reduce-motion", "Reduce motion", self.comfort.reduced_motion, theme)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.comfort.reduced_motion = !this.comfort.reduced_motion;
                        cx.set_reduce_motion(this.comfort.reduced_motion);
                        this.save_comfort();
                        cx.notify();
                    }))
                    .into_any_element(),
                theme,
            ))
            .child(
                div()
                    .h(px(1.))
                    .mx_4()
                    .bg(if theme.is_dark { gpui::rgba(0xffffff12) } else { gpui::rgba(0x00000010) }),
            )
            .child(theme::settings_row(
                "High contrast",
                "Increase contrast for text and borders",
                theme::toggle_switch("high-contrast", "High contrast", self.comfort.high_contrast, theme)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.comfort.high_contrast = !this.comfort.high_contrast;
                        this.save_comfort();
                        cx.notify();
                    }))
                    .into_any_element(),
                theme,
            ))
    }
    pub(super) fn render_comfort(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let panel = self.comfort.panel.as_ref()?;
        let title = match panel {
            Panel::Apps(_) => "Open With",
            Panel::Disk => "Storage",
        };
        let mut body = div()
            .id("comfort-body")
            .min_h_0()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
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
                            .h(px(36.))
                            .px_3()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(theme.accent.opacity(0.65))
                            .bg(theme.search_fill)
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon("search", 14.).text_color(theme.text_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .text_size(px(13.))
                                    .child(if self.comfort.query.is_empty() {
                                        div()
                                            .flex()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(15.))
                                                    .mr(px(1.))
                                                    .bg(theme.text_primary),
                                            )
                                            .child(
                                                div()
                                                    .text_color(theme.text_faint)
                                                    .child("Type to filter apps…"),
                                            )
                                            .into_any_element()
                                    } else {
                                        div()
                                            .flex()
                                            .items_center()
                                            .text_color(theme.text_primary)
                                            .child(self.comfort.query.clone())
                                            .child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(15.))
                                                    .ml(px(1.))
                                                    .bg(theme.text_primary),
                                            )
                                            .into_any_element()
                                    }),
                            ),
                    );
                if self.comfort.loading {
                    body = body.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.text_muted)
                            .child("Loading…"),
                    );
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
                    body = body.child(
                        div()
                            .py_3()
                            .text_size(px(12.))
                            .text_color(theme.text_muted)
                            .child("No matching installed applications. Try the desktop chooser."),
                    );
                }
                let mut list = div().flex().flex_col().gap_1();
                for (index, app) in apps.into_iter().enumerate() {
                    let is_selected = index == self.comfort.selected_app;
                    let app_icon = if app.terminal {
                        "nav-terminal"
                    } else {
                        "app-window"
                    };
                    list = list.child(
                        theme_button(("choose-app", index), ButtonLook::Ghost, theme)
                            .w_full()
                            .h(px(36.))
                            .px_2p5()
                            .rounded(px(8.))
                            .justify_start()
                            .gap_2p5()
                            .bg(if is_selected {
                                theme.sidebar_selected
                            } else {
                                gpui::transparent_black()
                            })
                            .child(icon(app_icon, 16.).text_color(if is_selected {
                                theme.text_primary
                            } else {
                                theme.text_muted
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(theme.text_primary)
                                    .child(app.name.clone()),
                            )
                            .when(app.terminal, |row| {
                                row.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(theme.text_faint)
                                        .child("Terminal"),
                                )
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.comfort.selected_app = index;
                                cx.notify();
                            })),
                    );
                }
                body = body.child(list).child(
                    theme_button("remember-app", ButtonLook::Ghost, theme)
                        .rounded(px(8.))
                        .justify_start()
                        .gap_2()
                        .child(
                            div()
                                .size(px(15.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(if self.comfort.remember {
                                    theme.accent
                                } else {
                                    theme.button_border
                                })
                                .bg(if self.comfort.remember {
                                    theme.accent
                                } else {
                                    gpui::transparent_black()
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(self.comfort.remember, |cb| {
                                    cb.child(icon("check-hi", 10.).text_color(gpui::white()))
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.text_muted)
                                .child(format!("Always use for {}", self.comfort.mime)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.comfort.remember = !this.comfort.remember;
                            cx.notify();
                        })),
                );
            }
            Panel::Disk => {
                body = body.child(self.render_storage(theme, cx));
            }
        }
        if let Some(error) = self.comfort.error.as_ref() {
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
                        .w(px(if matches!(panel, Panel::Disk) {
                            920.
                        } else {
                            640.
                        }))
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
    fn shortcut_groups_include_every_command_once() {
        let listed=SHORTCUT_GROUPS.iter().flat_map(|(_, commands)| commands.iter().copied()).collect::<Vec<_>>();
        let unique=listed.iter().copied().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(listed.len(),unique.len());
        assert_eq!(unique,SHORTCUTS.iter().map(|(name,_)|*name).collect());
    }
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
