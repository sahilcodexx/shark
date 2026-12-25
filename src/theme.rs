//! Appearance tokens and styling utilities for Shark GPUI file manager.

use gpui::{
    div, px, rgb, svg, AnimationExt, BoxShadow, Div, ElementId, FontWeight, Hsla, Role, Stateful, Svg, Window,
    prelude::*,
};
use serde::{Deserialize, Serialize};

pub const RADIUS_THUMB: f32 = 6.;
pub const RADIUS_ROW: f32 = 8.;
pub const RADIUS_CARD: f32 = 12.;
pub const RADIUS_PILL: f32 = 16.;

pub const TEXT_CAPTION: f32 = 11.;
pub const TEXT_SMALL: f32 = 12.;
pub const TEXT_BODY: f32 = 13.;
pub const TEXT_TITLE: f32 = 14.;
pub const TEXT_HEADER: f32 = 16.;

pub const TITLE_BAR_HEIGHT: f32 = 50.;
pub const ROW_HEIGHT: f32 = 32.;
pub const BUTTON_HEIGHT: f32 = 32.;

pub const RADIUS_PANEL: f32 = 14.;
pub const RADIUS_SIDEBAR: f32 = 14.;
pub const SIDEBAR_PANEL_WIDTH: f32 = 206.;
pub const SIDEBAR_ROW_HEIGHT: f32 = 26.;
pub const PANEL_MARGIN: f32 = 8.;
pub const PANEL_GAP: f32 = 12.;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug)]
pub struct ThemeColors {
    pub is_dark: bool,
    pub canvas: Hsla,
    pub pane: Hsla,
    pub card: Hsla,
    pub card_border: Hsla,
    pub card_hover: Hsla,
    pub sidebar: Hsla,
    pub sidebar_border: Hsla,
    pub topbar: Hsla,
    pub topbar_border: Hsla,
    pub text_primary: Hsla,
    pub text_muted: Hsla,
    pub text_faint: Hsla,
    pub accent: Hsla,
    pub selection: Hsla,
    pub button_fill: Hsla,
    pub button_border: Hsla,
    pub button_hover: Hsla,
    pub search_fill: Hsla,
    pub search_border: Hsla,
    pub sidebar_hover: Hsla,
    pub sidebar_selected: Hsla,
    pub surface_border: Hsla,
    pub shadow_soft: Hsla,
    pub shadow_panel: Hsla,
}

impl ThemeColors {
    pub fn light(is_frosted: bool) -> Self {
        if is_frosted {
            Self {
                is_dark: false,
                canvas: gpui::rgba(0xf4f5f8c0).into(), // ~75% translucent frosted mist
                pane: gpui::rgba(0xffffff00).into(),
                card: gpui::rgba(0xffffffea).into(),
                card_border: gpui::rgba(0x0000001e).into(),
                card_hover: gpui::rgba(0x00000010).into(),
                sidebar: gpui::rgba(0xedeff499).into(), // ~60% translucent floating sidebar
                sidebar_border: gpui::rgba(0x00000018).into(),
                topbar: gpui::rgba(0xf6f6f800).into(),
                topbar_border: gpui::rgba(0x00000015).into(),
                text_primary: rgb(0x1d1d1f).into(),
                text_muted: rgb(0x5c5c62).into(),
                text_faint: rgb(0x8e8e93).into(),
                accent: rgb(0x007aff).into(),
                selection: gpui::rgba(0x007aff28).into(),
                button_fill: gpui::rgba(0xffffffc8).into(),
                button_border: gpui::rgba(0x00000018).into(),
                button_hover: gpui::rgba(0x00000010).into(),
                search_fill: gpui::rgba(0x00000010).into(),
                search_border: gpui::rgba(0x00000016).into(),
                sidebar_hover: gpui::rgba(0x00000012).into(),
                sidebar_selected: gpui::rgba(0x007aff24).into(),
                surface_border: gpui::rgba(0x00000016).into(),
                shadow_soft: gpui::rgba(0x00000014).into(),
                shadow_panel: gpui::rgba(0x00000024).into(),
            }
        } else {
            Self {
                is_dark: false,
                canvas: rgb(0xf2f2f5).into(),
                pane: rgb(0xffffff).into(), // Pure crisp white for main file browser
                card: rgb(0xffffff).into(),
                card_border: rgb(0xe5e5ea).into(),
                card_hover: rgb(0xf3f4f6).into(),
                sidebar: rgb(0xf0f0f3).into(), // macOS light gray floating sidebar
                sidebar_border: rgb(0xdcdce2).into(),
                topbar: rgb(0xf6f6f8).into(),
                topbar_border: rgb(0xe5e5ea).into(),
                text_primary: rgb(0x1d1d1f).into(),
                text_muted: rgb(0x5c5c62).into(),
                text_faint: rgb(0x8e8e93).into(),
                accent: rgb(0x007aff).into(), // Apple system blue
                selection: gpui::rgba(0x007aff20).into(),
                button_fill: rgb(0xffffff).into(),
                button_border: rgb(0xdcdce2).into(),
                button_hover: rgb(0xf0f0f4).into(),
                search_fill: rgb(0xe8e8ed).into(),
                search_border: rgb(0xd8d8de).into(),
                sidebar_hover: rgb(0xe9e9ef).into(),
                sidebar_selected: rgb(0xdcdce2).into(),
                surface_border: rgb(0xe2e2e8).into(),
                shadow_soft: gpui::rgba(0x00000014).into(),
                shadow_panel: gpui::rgba(0x00000024).into(),
            }
        }
    }

    pub fn dark(is_frosted: bool) -> Self {
        if is_frosted {
            Self {
                is_dark: true,
                canvas: gpui::rgba(0x141620cc).into(), // ~80% translucent smoky obsidian glass
                pane: gpui::rgba(0x1c1c2200).into(),
                card: gpui::rgba(0x1e212deb).into(),
                card_border: gpui::rgba(0xffffff22).into(),
                card_hover: gpui::rgba(0xffffff15).into(),
                sidebar: gpui::rgba(0x20212bc9).into(), // Tinted glass stays distinct from the dark canvas
                sidebar_border: gpui::rgba(0xffffff25).into(),
                topbar: gpui::rgba(0x22222a00).into(),
                topbar_border: gpui::rgba(0xffffff18).into(),
                text_primary: rgb(0xf5f5f7).into(),
                text_muted: rgb(0xa1a1a6).into(),
                text_faint: rgb(0x6e6e73).into(),
                accent: rgb(0x0a84ff).into(),
                selection: gpui::rgba(0x0a84ff35).into(),
                button_fill: gpui::rgba(0x262a39b8).into(),
                button_border: gpui::rgba(0xffffff20).into(),
                button_hover: gpui::rgba(0xffffff18).into(),
                search_fill: gpui::rgba(0xffffff14).into(),
                search_border: gpui::rgba(0xffffff1a).into(),
                sidebar_hover: gpui::rgba(0xffffff15).into(),
                sidebar_selected: gpui::rgba(0x0a84ff30).into(),
                surface_border: gpui::rgba(0xffffff1a).into(),
                shadow_soft: gpui::rgba(0x00000055).into(),
                shadow_panel: gpui::rgba(0x00000066).into(),
            }
        } else {
            Self {
                is_dark: true,
                canvas: rgb(0x141418).into(),
                pane: rgb(0x1c1c22).into(), // Solid rich dark background
                card: rgb(0x24242c).into(),
                card_border: rgb(0x31313c).into(),
                card_hover: rgb(0x2a2a34).into(),
                sidebar: rgb(0x22232a).into(), // Solid dark sidebar
                sidebar_border: rgb(0x282832).into(),
                topbar: rgb(0x22222a).into(),
                topbar_border: rgb(0x2e2e3a).into(),
                text_primary: rgb(0xf5f5f7).into(),
                text_muted: rgb(0xa1a1a6).into(),
                text_faint: rgb(0x6e6e73).into(),
                accent: rgb(0x0a84ff).into(),
                selection: gpui::rgba(0x0a84ff35).into(),
                button_fill: rgb(0x282832).into(),
                button_border: rgb(0x383844).into(),
                button_hover: rgb(0x32323e).into(),
                search_fill: rgb(0x282832).into(),
                search_border: rgb(0x383844).into(),
                sidebar_hover: rgb(0x23232c).into(),
                sidebar_selected: rgb(0x2e2e38).into(),
                surface_border: rgb(0x33333d).into(),
                shadow_soft: gpui::rgba(0x00000055).into(),
                shadow_panel: gpui::rgba(0x00000066).into(),
            }
        }
    }

    pub fn with_high_contrast(mut self) -> Self {
        let ink=if self.is_dark {gpui::white()}else{gpui::black()};
        let surface=if self.is_dark {gpui::rgb(0x101114).into()}else{gpui::white()};
        self.text_primary=ink;self.text_muted=ink;self.text_faint=ink;
        self.card=surface;self.sidebar=surface;self.canvas=surface;
        self.search_border=ink;self.button_border=ink;self.sidebar_border=ink;
        self
    }

    pub fn resolve(mode: ThemeMode, window: &Window, background_mode: &str) -> Self {
        let is_dark = match mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => matches!(
                window.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            ),
        };
        let is_frosted = background_mode != "solid";
        if is_dark {
            Self::dark(is_frosted)
        } else {
            Self::light(is_frosted)
        }
    }
}

/// Restrained two-layer shadow used by floating panels and inspector surfaces.
pub fn floating_panel_shadows(theme: &ThemeColors) -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(1.), theme.shadow_soft)
            .blur_radius(px(3.))
            .spread_radius(px(0.)),
        BoxShadow::new(px(0.), px(12.), theme.shadow_panel)
            .blur_radius(px(28.))
            .spread_radius(px(0.)),
    ]
}

/// Smaller contact shadow for toolbar controls and search fields.
pub fn control_shadow(theme: &ThemeColors) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(1.), theme.shadow_soft)
        .blur_radius(px(2.))
        .spread_radius(px(0.))]
}

/// Rich macOS popover drop shadow with ambient depth and sharp contact layer.
pub fn popover_shadows(theme: &ThemeColors) -> Vec<BoxShadow> {
    if theme.is_dark {
        vec![
            BoxShadow::new(px(0.), px(2.), gpui::rgba(0x00000050).into())
                .blur_radius(px(6.))
                .spread_radius(px(0.)),
            BoxShadow::new(px(0.), px(14.), gpui::rgba(0x00000075).into())
                .blur_radius(px(36.))
                .spread_radius(px(2.)),
            BoxShadow::new(px(0.), px(28.), gpui::rgba(0x00000050).into())
                .blur_radius(px(64.))
                .spread_radius(px(0.)),
        ]
    } else {
        vec![
            BoxShadow::new(px(0.), px(2.), gpui::rgba(0x00000010).into())
                .blur_radius(px(6.))
                .spread_radius(px(0.)),
            BoxShadow::new(px(0.), px(12.), gpui::rgba(0x00000022).into())
                .blur_radius(px(32.))
                .spread_radius(px(1.)),
            BoxShadow::new(px(0.), px(24.), gpui::rgba(0x00000012).into())
                .blur_radius(px(56.))
                .spread_radius(px(0.)),
        ]
    }
}

// Fallback tokens for static calls
pub fn card_fill() -> Hsla {
    rgb(0x24242c).into()
}

pub fn glass_button_fill() -> Hsla {
    gpui::rgba(0xffffff15).into()
}

pub fn glass_button_hover() -> Hsla {
    gpui::rgba(0xffffff28).into()
}

pub fn glass_button_active() -> Hsla {
    gpui::rgba(0xffffff3d).into()
}

pub fn glass_border() -> Hsla {
    gpui::rgba(0xffffff22).into()
}

pub fn glass_border_subtle() -> Hsla {
    gpui::rgba(0xffffff10).into()
}

pub fn glass_border_highlight() -> Hsla {
    gpui::rgba(0xffffff42).into()
}

pub fn glass_selection() -> Hsla {
    gpui::rgba(0x0a84ff35).into()
}

pub fn mac_close() -> Hsla {
    rgb(0xff5f56).into()
}

pub fn mac_minimize() -> Hsla {
    rgb(0xffbd2e).into()
}

pub fn mac_zoom() -> Hsla {
    rgb(0x27c93f).into()
}

pub fn border_color() -> Hsla {
    rgb(0x2e2e3a).into()
}

pub fn settings_row(
    title: impl Into<gpui::SharedString>,
    description: impl Into<gpui::SharedString>,
    control: gpui::AnyElement,
    theme: &ThemeColors,
) -> Div {
    div()
        .min_h(px(60.))
        .px_4()
        .py_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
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
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.text_muted)
                        .child(description.into()),
                ),
        )
        .child(control)
}

pub fn toggle_switch(
    id: &'static str,
    aria_label: &'static str,
    enabled: bool,
    theme: &ThemeColors,
) -> Stateful<Div> {
    let knob_target = if enabled { 17. } else { 3. };
    let knob_id = gpui::SharedString::from(format!("{id}-knob"));
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .cursor_pointer()
        .relative()
        .w(px(38.))
        .h(px(24.))
        .flex_shrink_0()
        .rounded_full()
        .bg(if enabled {
            theme.accent
        } else {
            theme.text_faint.opacity(0.38)
        })
        .hover(|d| d.opacity(0.88))
        .child(
            div()
                .id(knob_id.clone())
                .absolute()
                .top(px(3.))
                .size(px(18.))
                .rounded_full()
                .bg(gpui::white())
                .shadow(control_shadow(theme))
                .with_spring(
                    knob_id,
                    gpui::SpringAnimation::new(gpui::SpringConfig::new(500.0, 36.0, 0.65))
                        .to(knob_target),
                    |knob, x| knob.left(px(x)),
                ),
        )
}

pub fn accent() -> Hsla {
    rgb(0x38bdf8).into()
}

pub fn accent_hover() -> Hsla {
    rgb(0x0284c7).into()
}

pub fn on_accent() -> Hsla {
    rgb(0xffffff).into()
}

pub fn selection_fill() -> Hsla {
    gpui::hsla(204. / 360., 0.9, 0.45, 0.35)
}

pub fn hover_fill() -> Hsla {
    gpui::hsla(215. / 360., 0.2, 0.25, 0.4)
}

pub fn danger() -> Hsla {
    rgb(0xf43f5e).into()
}

pub fn success() -> Hsla {
    rgb(0x10b981).into()
}

pub fn warning() -> Hsla {
    rgb(0xf59e0b).into()
}

pub fn content(alpha: f32) -> Hsla {
    gpui::hsla(215. / 360., 0.15, 0.96, alpha)
}

pub fn text_primary() -> Hsla {
    rgb(0xf5f5f7).into()
}

pub fn text_muted() -> Hsla {
    rgb(0xa1a1a6).into()
}

pub fn text_faint() -> Hsla {
    rgb(0x6e6e73).into()
}

/// Icon helper using embedded assets
pub fn icon(name: &'static str, side: f32) -> Svg {
    svg()
        .path(name)
        .size(px(side))
        .text_color(text_muted())
        .flex_shrink_0()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonLook {
    Ghost,
    Secondary,
    Primary,
    Destructive,
    Disabled,
}

pub fn theme_chip(
    id: impl Into<ElementId>,
    selected: bool,
    theme: &ThemeColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .h(px(26.))
        .px(px(11.))
        .flex_shrink_0()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .text_size(px(12.))
        .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
        .cursor_pointer()
        .map(|d| {
            if selected {
                d.bg(theme.accent)
                    .text_color(gpui::white())
                    .shadow(control_shadow(theme))
                    .hover(|s| s.opacity(0.92))
                    .active(|s| s.opacity(0.85))
            } else if theme.is_dark {
                d.bg(gpui::rgba(0xffffff10))
                    .border_1()
                    .border_color(gpui::rgba(0xffffff14))
                    .text_color(theme.text_primary)
                    .hover(|s| s.bg(gpui::rgba(0xffffff1e)).border_color(gpui::rgba(0xffffff26)))
                    .active(|s| s.bg(gpui::rgba(0xffffff28)))
            } else {
                d.bg(gpui::rgba(0x00000008))
                    .border_1()
                    .border_color(gpui::rgba(0x0000000e))
                    .text_color(theme.text_primary)
                    .hover(|s| s.bg(gpui::rgba(0x00000012)).border_color(gpui::rgba(0x00000018)))
                    .active(|s| s.bg(gpui::rgba(0x0000001a)))
            }
        })
}

pub fn macos_segmented_track(id: impl Into<ElementId>, theme: &ThemeColors) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(28.))
        .w_full()
        .p(px(2.))
        .rounded_full()
        .bg(if theme.is_dark { gpui::rgba(0xffffff0e) } else { gpui::rgba(0x00000008) })
        .border_1()
        .border_color(if theme.is_dark { gpui::rgba(0xffffff12) } else { gpui::rgba(0x0000000e) })
        .flex()
        .items_center()
        .gap(px(2.))
}

pub fn macos_segmented_item(
    id: impl Into<ElementId>,
    selected: bool,
    theme: &ThemeColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .flex_1()
        .h_full()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.5))
        .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
        .cursor_pointer()
        .map(|d| {
            if selected {
                d.bg(theme.accent)
                    .text_color(gpui::white())
                    .shadow(control_shadow(theme))
            } else {
                d.text_color(theme.text_muted)
                    .hover(|s| s.bg(if theme.is_dark { gpui::rgba(0xffffff12) } else { gpui::rgba(0x0000000a) }).text_color(theme.text_primary))
            }
        })
}

pub fn theme_button(id: impl Into<ElementId>, look: ButtonLook, theme: &ThemeColors) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .when(look != ButtonLook::Disabled, |d| d.focusable().tab_stop(true).focus_visible(|style| style.border_2().border_color(theme.accent)))
        .h(px(BUTTON_HEIGHT))
        .px(px(if look == ButtonLook::Ghost { 10. } else { 14. }))
        .flex_shrink_0()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .text_size(px(TEXT_SMALL))
        .font_weight(if look == ButtonLook::Primary { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
        .when(look != ButtonLook::Disabled, |d| d.cursor_pointer())
        .map(|d| match look {
            ButtonLook::Ghost => d
                .text_color(theme.text_muted)
                .hover(|s| s.bg(theme.button_hover).text_color(theme.text_primary))
                .active(|s| s.bg(theme.selection)),
            ButtonLook::Secondary => d
                .bg(theme.button_fill)
                .border_1()
                .border_color(theme.button_border)
                .text_color(theme.text_primary)
                .shadow(control_shadow(theme))
                .hover(|s| s.bg(theme.button_hover))
                .active(|s| s.bg(theme.sidebar_selected)),
            ButtonLook::Primary => d
                .bg(theme.accent)
                .text_color(gpui::white())
                .shadow(control_shadow(theme))
                .hover(|s| s.opacity(0.92))
                .active(|s| s.opacity(0.85)),
            ButtonLook::Destructive => d
                .bg(danger())
                .text_color(gpui::white())
                .hover(|s| s.opacity(0.9)),
            ButtonLook::Disabled => d
                .bg(theme.button_fill.opacity(0.5))
                .text_color(theme.text_faint),
        })
}

pub fn button(id: impl Into<ElementId>, look: ButtonLook) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .h(px(BUTTON_HEIGHT))
        .px(px(if look == ButtonLook::Ghost { 8. } else { 12. }))
        .flex_shrink_0()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .text_size(px(TEXT_SMALL))
        .font_weight(if look == ButtonLook::Primary { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
        .when(look != ButtonLook::Disabled, |d| d.cursor_pointer())
        .map(|d| match look {
            ButtonLook::Ghost => d
                .text_color(text_muted())
                .hover(|s| s.bg(hover_fill()).text_color(text_primary()))
                .active(|s| s.bg(selection_fill())),
            ButtonLook::Secondary => d
                .bg(card_fill())
                .border_1()
                .border_color(border_color())
                .text_color(text_primary())
                .hover(|s| s.bg(hover_fill()))
                .active(|s| s.bg(selection_fill())),
            ButtonLook::Primary => d
                .bg(accent())
                .text_color(gpui::black())
                .hover(|s| s.opacity(0.9))
                .active(|s| s.opacity(0.8)),
            ButtonLook::Destructive => d
                .bg(danger())
                .text_color(on_accent())
                .hover(|s| s.opacity(0.9)),
            ButtonLook::Disabled => d
                .bg(content(0.05))
                .text_color(content(0.25)),
        })
}

pub fn icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    active: bool,
    enabled: bool,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .role(Role::Button)
        .size(px(BUTTON_HEIGHT))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0();

    if !enabled {
        return base
            .text_color(text_faint())
            .child(icon(name, 16.).text_color(text_faint()));
    }

    let ink = if active { accent() } else { text_muted() };

    base
        .aria_label(name.replace('-', " "))
        .focusable()
        .tab_stop(true)
        .focus_visible(|style| style.border_2().border_color(accent()))
        .cursor_pointer()
        .when(active, |d| d.bg(selection_fill()))
        .hover(|s| s.bg(hover_fill()).text_color(text_primary()))
        .active(|s| s.bg(selection_fill()))
        .child(icon(name, 16.).text_color(ink))
}

/// macOS-style joint container for grouped buttons (Share, Tag, More in Image 2)
pub fn macos_joint_container(id: impl Into<ElementId>, theme: &ThemeColors) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(BUTTON_HEIGHT))
        .bg(theme.button_fill)
        .border_1()
        .border_color(theme.button_border)
        .rounded_full()
        .shadow(control_shadow(theme))
        .flex()
        .items_center()
        .px(px(3.))
        .gap(px(2.))
        .flex_shrink_0()
}

/// Capsule container for the unified back/forward navigation control.
pub fn macos_capsule_container(id: impl Into<ElementId>, theme: &ThemeColors) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(BUTTON_HEIGHT))
        .bg(theme.button_fill)
        .border_1()
        .border_color(theme.button_border)
        .rounded_full()
        .shadow(control_shadow(theme))
        .flex()
        .items_center()
        .px(px(3.))
        .gap(px(2.))
        .flex_shrink_0()
}

/// Button inside the joint container with subtle hover and active state
pub fn macos_joint_button(
    id: impl Into<ElementId>,
    name: &'static str,
    active: bool,
    enabled: bool,
    theme: &ThemeColors,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .role(Role::Button)
        .h(px(BUTTON_HEIGHT - 6.))
        .px(px(8.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0();

    if !enabled {
        return base
            .text_color(theme.text_muted.opacity(0.45))
            .child(icon(name, 16.).text_color(theme.text_muted.opacity(0.45)));
    }

    base
        .cursor_pointer()
        .when(active, |d| {
            d.bg(if theme.is_dark { gpui::rgba(0xffffff2b) } else { rgb(0xffffff) })
                .border_1()
                .border_color(if theme.is_dark { gpui::rgba(0xffffff30) } else { rgb(0xd0d0d8) })
                .shadow(control_shadow(theme))
        })
        .when(!active, |d| {
            d.hover(|s| s.bg(theme.button_hover).text_color(theme.text_primary))
        })
        .child(icon(name, 16.).text_color(if active { theme.text_primary } else { theme.text_muted }))
}

/// macOS-style segmented container for grouped buttons (e.g. < | > navigation, view switchers)
pub fn glass_segmented_container(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(BUTTON_HEIGHT))
        .bg(glass_button_fill())
        .border_1()
        .border_color(glass_border())
        .rounded(px(7.))
        .flex()
        .items_center()
        .p(px(2.))
        .gap(px(1.))
        .flex_shrink_0()
}

/// Segment button inside a segmented container
pub fn glass_segment_button(
    id: impl Into<ElementId>,
    name: &'static str,
    active: bool,
    enabled: bool,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .role(Role::Button)
        .h(px(BUTTON_HEIGHT - 4.))
        .px(px(8.))
        .rounded(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0();

    if !enabled {
        return base
            .text_color(text_faint())
            .child(icon(name, 13.).text_color(text_faint()));
    }

    base
        .cursor_pointer()
        .when(active, |d| {
            d.bg(gpui::rgba(0xffffff2b))
                .border_1()
                .border_color(gpui::rgba(0xffffff3d))
        })
        .when(!active, |d| {
            d.hover(|s| s.bg(gpui::rgba(0xffffff18)))
        })
        .child(
            icon(name, 13.)
                .text_color(if active { text_primary() } else { text_muted() }),
        )
}

/// macOS-style frosted glass icon button
pub fn glass_icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    active: bool,
    enabled: bool,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .role(Role::Button)
        .h(px(BUTTON_HEIGHT))
        .w(px(BUTTON_HEIGHT + 4.))
        .rounded(px(7.))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0();

    if !enabled {
        return base
            .bg(glass_button_fill().opacity(0.3))
            .border_color(glass_border_subtle())
            .text_color(text_faint())
            .child(icon(name, 14.).text_color(text_faint()));
    }

    let ink = if active { accent() } else { text_muted() };

    base
        .cursor_pointer()
        .map(|d| {
            if active {
                d.bg(glass_selection())
                    .border_color(accent().opacity(0.6))
            } else {
                d.bg(glass_button_fill())
                    .border_color(glass_border())
            }
        })
        .hover(|s| {
            s.bg(glass_button_hover())
                .border_color(glass_border_highlight())
                .text_color(text_primary())
        })
        .active(|s| s.bg(glass_button_active()))
        .child(icon(name, 14.).text_color(if active { text_primary() } else { ink }))
}

/// Shared command row for Tools, toolbar and file menus.
pub fn menu_item(id: impl Into<ElementId>, label: impl Into<gpui::SharedString>, glyph: &'static str, shortcut: Option<String>, enabled: bool, theme: &ThemeColors) -> Stateful<Div> {
    theme_button(id, if enabled {ButtonLook::Ghost} else {ButtonLook::Disabled}, theme)
        .w_full().h(px(32.)).px_2().gap_2().rounded(px(6.)).justify_start()
        .text_size(px(TEXT_BODY)).text_color(if enabled {theme.text_primary}else{theme.text_faint})
        .child(icon(glyph,14.).flex_shrink_0().text_color(theme.text_muted))
        .child(div().flex_1().min_w_0().child(label.into()))
        .when_some(shortcut, |row, key| row.child(div().flex_shrink_0().text_size(px(11.)).text_color(theme.text_muted)
            .child(key.split('-').map(|part|match part {"ctrl"=>"Ctrl".into(),"alt"=>"Alt".into(),"shift"=>"Shift".into(),"delete"=>"Del".into(),"left"=>"←".into(),"right"=>"→".into(),"up"=>"↑".into(),other=>other.to_uppercase()}).collect::<Vec<String>>().join("+"))))
}
