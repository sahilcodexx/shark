//! Custom tag manager modal (add, rename, recolor, delete tags).
use super::*;

pub(super) const TAG_SWATCHES: &[(&str, &str)] = &[
    ("Red", "ff453a"),
    ("Orange", "ff9f0a"),
    ("Yellow", "ffd60a"),
    ("Green", "30d158"),
    ("Teal", "2dd4bf"),
    ("Blue", "0a84ff"),
    ("Purple", "bf5af2"),
    ("Pink", "ff375f"),
];

pub(super) fn parse_tag_color(hex: &str) -> Hsla {
    u32::from_str_radix(hex.trim_start_matches('#'), 16)
        .map(|val| gpui::rgb(val).into())
        .unwrap_or_else(|_| gpui::rgb(0x0a84ff).into())
}

impl MainWindow {
    pub(super) fn save_tag_defs_and_tags(&self) {
        let defs = self.tag_defs.clone();
        let tags = self.tags.clone();
        crate::config::Config::update(|config| {
            config.tag_defs = defs;
            config.tags = tags;
        });
    }

    pub(super) fn tag_manager_handle_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.show_tag_manager {
            return false;
        }
        let key = ev.keystroke.key.as_str();
        match key {
            "escape" => {
                self.show_tag_manager = false;
                self.tag_editing_idx = None;
                self.tag_name_field.set_text("");
                cx.notify();
                true
            }
            "enter" => {
                self.commit_tag_manager_input(cx);
                true
            }
            _ => {
                let mut to_copy = None;
                let handled = self.tag_name_field.handle_key(
                    ev.keystroke.key.as_str(),
                    ev.keystroke.key_char.as_deref(),
                    ev.keystroke.modifiers,
                    || cx.read_from_clipboard().and_then(|item| item.text()),
                    |text| to_copy = Some(text),
                );
                if let Some(text) = to_copy {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                }
                if handled {
                    cx.notify();
                }
                true
            }
        }
    }

    fn commit_tag_manager_input(&mut self, cx: &mut Context<Self>) {
        let name = self.tag_name_field.text.trim().to_string();
        if name.is_empty() {
            return;
        }
        let color = self.tag_new_color.to_string();
        if let Some(idx) = self.tag_editing_idx.take() {
            if let Some(old_name) = self.tag_defs.get(idx).map(|d| d.name.clone()) {
                if old_name != name && self.tag_defs.iter().any(|d| d.name == name) {
                    self.tag_editing_idx = Some(idx);
                    return;
                }
                if let Some(def) = self.tag_defs.get_mut(idx) {
                    def.name = name.clone();
                    def.color = color;
                }
                if old_name != name {
                    for list in self.tags.values_mut() {
                        for item in list.iter_mut() {
                            if *item == old_name {
                                *item = name.clone();
                            }
                        }
                    }
                    if self.active_tag.as_deref() == Some(old_name.as_str()) {
                        self.active_tag = Some(name);
                    }
                }
            }
        } else if !self.tag_defs.iter().any(|d| d.name == name) {
            self.tag_defs.push(crate::config::TagDef { name, color });
        }
        self.tag_name_field.set_text("");
        self.save_tag_defs_and_tags();
        self.sort_and_filter();
        cx.notify();
    }

    pub(super) fn delete_tag_def(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx >= self.tag_defs.len() {
            return;
        }
        let removed = self.tag_defs.remove(idx).name;
        self.tags.retain(|_, list| {
            list.retain(|tag| tag != &removed);
            !list.is_empty()
        });
        if self.active_tag.as_deref() == Some(removed.as_str()) {
            self.active_tag = None;
        }
        if self.tag_editing_idx == Some(idx) {
            self.tag_editing_idx = None;
            self.tag_name_field.set_text("");
        }
        self.save_tag_defs_and_tags();
        self.sort_and_filter();
        cx.notify();
    }

    pub(super) fn render_tag_manager(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.show_tag_manager {
            return None;
        }
        let editing = self.tag_editing_idx.is_some();
        let epoch = self.popover_epoch;
        Some(
            div()
                .id("tag-manager-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(0x00000055))
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_tag_manager = false;
                    this.tag_editing_idx = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("tag-manager-card")
                        .relative()
                        .w(px(380.))
                        .max_w_full()
                        .max_h(px(460.))
                        .p_4()
                        .rounded(px(14.))
                        .border_1()
                        .border_color(theme.surface_border)
                        .bg(Hsla {
                            a: 1.,
                            ..theme.card
                        })
                        .shadow(theme::floating_panel_shadows(theme))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(15.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child("Manage Tags"),
                                )
                                .child(
                                    icon_button("close-tag-manager", "cancel-01", false, true, theme)
                                        .aria_label("Close tag manager")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.show_tag_manager = false;
                                            this.tag_editing_idx = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .id("tag-manager-list")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(self.tag_defs.iter().enumerate().map(|(idx, def)| {
                                    let is_editing = self.tag_editing_idx == Some(idx);
                                    let edit_name = def.name.clone();
                                    let edit_color = def.color.clone();
                                    div()
                                        .h(px(32.))
                                        .px_2()
                                        .rounded(px(8.))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .when(is_editing, |row| row.bg(theme.selection))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .size(px(10.))
                                                        .rounded_full()
                                                        .bg(parse_tag_color(&def.color)),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(13.))
                                                        .text_color(theme.text_primary)
                                                        .child(def.name.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    icon_button(("edit-tag", idx), "pencil", is_editing, true, theme)
                                                        .size(px(24.))
                                                        .aria_label("Rename tag")
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.tag_editing_idx = Some(idx);
                                                            this.tag_name_field.set_text(edit_name.clone());
                                                            if let Some((_, hex)) = TAG_SWATCHES
                                                                .iter()
                                                                .find(|(_, hex)| *hex == edit_color)
                                                            {
                                                                this.tag_new_color = hex;
                                                            }
                                                            cx.notify();
                                                        })),
                                                )
                                                .child(
                                                    icon_button(("delete-tag", idx), "trash", false, true, theme)
                                                        .size(px(24.))
                                                        .aria_label("Delete tag")
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.delete_tag_def(idx, cx);
                                                        })),
                                                ),
                                        )
                                })),
                        )
                        .child(
                            div()
                                .pt_2()
                                .border_t_1()
                                .border_color(theme.surface_border)
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .children(TAG_SWATCHES.iter().enumerate().map(|(i, (label, hex))| {
                                            let selected = self.tag_new_color == *hex;
                                            let chosen = *hex;
                                            div()
                                                .id(("tag-swatch", i))
                                                .role(Role::Button)
                                                .aria_label(*label)
                                                .cursor_pointer()
                                                .size(px(22.))
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .border_2()
                                                .border_color(if selected {
                                                    theme.text_primary
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.tag_new_color = chosen;
                                                    cx.notify();
                                                }))
                                                .child(
                                                    div()
                                                        .size(px(14.))
                                                        .rounded_full()
                                                        .bg(parse_tag_color(hex)),
                                                )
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
                                                .min_w_0()
                                                .h(px(30.))
                                                .px_2p5()
                                                .rounded(px(8.))
                                                .bg(theme.search_fill)
                                                .border_1()
                                                .border_color(theme.accent)
                                                .flex()
                                                .items_center()
                                                .child(self.tag_name_field.render_contents(
                                                    if editing { "Rename tag…" } else { "New tag name…" },
                                                    13.,
                                                    theme,
                                                )),
                                        )
                                        .child(
                                            theme_button("tag-manager-save", ButtonLook::Primary, theme)
                                                .child(if editing { "Save" } else { "Add" })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.commit_tag_manager_input(cx);
                                                })),
                                        ),
                                ),
                        )
                        .with_animation(
                            ("tag-manager-enter", epoch),
                            crate::ui::spring::SPRING_SILKY.into_animation(260),
                            |card, progress| {
                                card.top(px(10. * (1. - progress))).opacity(progress.clamp(0., 1.))
                            },
                        )
                )
                .into_any_element(),
        )
    }
}
