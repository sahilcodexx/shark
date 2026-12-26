//! Native storage overview with dither-core pixels painted by GPUI.
use super::*;
use crate::filesystem::storage as disk;
use dither_core::{Direction, Gradient, Tone};

pub(super) struct StorageState {
    pub capacity: Option<disk::Capacity>,
    pub summary: disk::Summary,
    pub running: bool,
    pub error: Option<String>,
    pub hover: Option<usize>,
    pub selected: Option<usize>,
    pub cancel: Arc<AtomicBool>,
}
impl Drop for StorageState {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

enum Update {
    Capacity(disk::Capacity),
    Progress(disk::Summary),
    Done(Result<disk::Summary, String>),
}
const COLORS: [u32; 12] = [
    0x509bff, 0x4bdc80, 0xfa6dac, 0x9b84ed, 0x4ddce6, 0xe4c453, 0xa6a9b0, 0xeb964a, 0xef6b71,
    0x737985, 0x414650, 0x383d46,
];
fn tone(index: usize) -> Tone {
    match index {
        0 => Tone::Blue,
        1 => Tone::Green,
        2 => Tone::Pink,
        3 => Tone::Purple,
        4 => Tone::Hue(185.),
        5 => Tone::Hue(55.),
        7 => Tone::Orange,
        8 => Tone::Red,
        _ => Tone::Grey,
    }
}
fn sizes(state: &StorageState) -> [u64; 12] {
    let Some(capacity) = &state.capacity else {
        return [0; 12];
    };
    let mut sizes = [0; 12];
    let mut remaining = capacity.used;
    for (index, &value) in state.summary.bytes.iter().enumerate() {
        sizes[index] = value.min(remaining);
        remaining -= sizes[index];
    }
    sizes[9] = remaining;
    sizes[10] = capacity.reserved;
    sizes[11] = capacity.available;
    sizes
}
fn label(index: usize) -> &'static str {
    if index < 9 {
        disk::LABELS[index]
    } else {
        match index {
            9 => "Not analyzed / filesystem overhead",
            10 => "Reserved space",
            _ => "Available",
        }
    }
}
const BAR_SPRING: gpui::SpringConfig = gpui::SpringConfig::new(150., 24.5, 1.);
const TILE_WIDTH: u32 = 24;
const TILE_HEIGHT: u32 = 105;

fn make_tile(index: usize) -> Arc<gpui::RenderImage> {
    let grid = Gradient::new(tone(index))
        .direction(Direction::Down)
        .density(if index >= 10 {
            0.04
        } else if index == 9 {
            0.14
        } else {
            0.8
        })
        .render(8, 35);
    // Rasterize once at 2x; the same Bayer tile repeats without stretching its dots.
    let mut buffer = image::RgbaImage::new(TILE_WIDTH * 2, TILE_HEIGHT * 2);
    for y in 0..buffer.height() {
        for x in 0..buffer.width() {
            let Some(color) = grid.get(x as usize / 6, y as usize / 6) else {
                continue;
            };
            let dx = (x % 6) as f32 + 0.5 - 3.;
            let dy = (y % 6) as f32 + 0.5 - 3.;
            let coverage = (2.3 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.);
            buffer.put_pixel(
                x,
                y,
                image::Rgba([color.b, color.g, color.r, (color.a as f32 * coverage) as u8]),
            );
        }
    }
    Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buffer)]))
}

fn texture_tile(index: usize) -> Arc<gpui::RenderImage> {
    static TILES: std::sync::OnceLock<[Arc<gpui::RenderImage>; 12]> = std::sync::OnceLock::new();
    TILES.get_or_init(|| std::array::from_fn(make_tile))[index].clone()
}

fn texture(index: usize) -> impl IntoElement {
    let tile = texture_tile(index);
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let count = (f32::from(bounds.size.width) / TILE_WIDTH as f32).ceil() as usize;
            for column in 0..count {
                let image_bounds = gpui::Bounds::new(
                    gpui::point(
                        bounds.left() + px(column as f32 * TILE_WIDTH as f32),
                        bounds.top(),
                    ),
                    gpui::size(px(TILE_WIDTH as f32), px(TILE_HEIGHT as f32)),
                );
                if let Err(error) = window.paint_image(
                    bounds,
                    image_bounds,
                    Default::default(),
                    tile.clone(),
                    0,
                    false,
                ) {
                    log::debug!("Could not paint storage texture: {error}");
                }
            }
            if bounds.size.width >= px(1.) {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        gpui::point(bounds.right() - px(1.), bounds.top()),
                        gpui::size(px(1.), bounds.size.height),
                    ),
                    gpui::rgb(COLORS[index]).opacity(if index >= 9 { 0.16 } else { 0.5 }),
                ));
            }
        },
    )
    .size_full()
}

impl MainWindow {
    pub(super) fn start_storage(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.comfort.storage = Some(StorageState {
            capacity: None,
            summary: Default::default(),
            running: true,
            error: None,
            hover: None,
            selected: None,
            cancel: cancel.clone(),
        });
        self.comfort.panel = Some(Panel::Disk);
        self.comfort.error = None;
        self.show_browser_tools = false;
        let (send, receive) = async_channel::bounded(4);
        let work_cancel = cancel.clone();
        cx.background_executor()
            .spawn(async move {
                let result = (|| {
                    // Warm the reusable tiles on the scan worker, before the chart mounts.
                    let _ = texture_tile(0);
                    if work_cancel.load(Ordering::Relaxed) {
                        return Err("Cancelled".into());
                    }
                    let capacity = disk::capacity(&path)?;
                    let root = capacity.root.clone();
                    if send.send_blocking(Update::Capacity(capacity)).is_err() {
                        return Err("Closed".into());
                    }
                    disk::analyze(&root, &work_cancel, |summary| {
                        let _ = send.try_send(Update::Progress(summary.clone()));
                    })
                })();
                let _ = send.send_blocking(Update::Done(result));
            })
            .detach();
        cx.spawn(async move |view, cx| {
            while let Ok(update) = receive.recv().await {
                let finished = matches!(&update, Update::Done(_));
                if view
                    .update(cx, |this, cx| {
                        let Some(state) = this
                            .comfort
                            .storage
                            .as_mut()
                            .filter(|state| Arc::ptr_eq(&state.cancel, &cancel))
                        else {
                            return;
                        };
                        match update {
                            Update::Capacity(capacity) => state.capacity = Some(capacity),
                            Update::Progress(summary) => state.summary = summary,
                            Update::Done(result) => {
                                state.running = false;
                                match result {
                                    Ok(summary) => state.summary = summary,
                                    Err(error) => state.error = Some(error),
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
    pub(super) fn render_storage(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> Div {
        let Some(state) = &self.comfort.storage else {
            return div().child("Reading storage capacity…");
        };
        let Some(capacity) = &state.capacity else {
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .text_color(theme.text_muted)
                .child(
                    state
                        .error
                        .clone()
                        .unwrap_or_else(|| "Reading storage capacity…".into()),
                )
                .when(state.error.is_some(), |body| {
                    body.child(
                        theme_button("retry-storage", ButtonLook::Secondary, theme)
                            .child("Retry")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_storage(this.current_path.clone(), cx)
                            })),
                    )
                });
        };
        let values = sizes(state);
        let selected = state.hover.or(state.selected);
        let subtitle = format!(
            "{} available of {}",
            crate::utils::format_size(capacity.available),
            crate::utils::format_size(capacity.total)
        );
        let rescan = capacity.root.clone();
        let open_root = capacity.root.clone();
        let mut card = div()
            .p_4()
            .rounded(px(14.))
            .border_1()
            .border_color(theme.surface_border)
            .bg(theme.card)
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(24.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(format!(
                                        "{} used",
                                        crate::utils::format_size(capacity.used)
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.text_muted)
                                    .child(format!("Volume {}", capacity.root.display())),
                            ),
                    )
                    .child(
                        theme_button("storage-rescan", ButtonLook::Secondary, theme)
                            .child(if state.running { "Stop Scan" } else { "Rescan" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(state) = &mut this.comfort.storage {
                                    if state.running {
                                        state.cancel.store(true, Ordering::Relaxed);
                                        cx.notify();
                                        return;
                                    }
                                }
                                this.start_storage(rescan.clone(), cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("storage-map")
                    .w_full()
                    .h(px(104.))
                    .flex()
                    .rounded(px(10.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme.surface_border)
                    .children(values.into_iter().enumerate().map(|(index, bytes)| {
                        let color = gpui::rgb(COLORS[index]);
                        div()
                            .id(("storage-segment", index))
                            .role(gpui::Role::Button)
                            .aria_label(format!(
                                "{}: {}",
                                label(index),
                                crate::utils::format_size(bytes)
                            ))
                            .when(bytes > 0, |segment| segment.focusable().tab_stop(true))
                            .focus_visible(|s| s.border_2().border_color(theme.accent))
                            .h_full()
                            .min_w_0()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .bg(if index >= 9 {
                                if selected == Some(index) {
                                    theme.sidebar_selected
                                } else if theme.is_dark {
                                    gpui::rgba(0xffffff0a).into()
                                } else {
                                    gpui::rgba(0x00000006).into()
                                }
                            } else {
                                color
                                    .opacity(if selected == Some(index) { 0.32 } else { 0.13 })
                                    .into()
                            })
                            .cursor_pointer()
                            .child(texture(index))
                            .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                                if let Some(state) = &mut this.comfort.storage {
                                    state.hover = if *hover { Some(index) } else { None };
                                }
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(state) = &mut this.comfort.storage {
                                    state.selected = Some(index);
                                }
                                cx.notify();
                            }))
                            .with_spring(
                                ("storage-width", index),
                                gpui::SpringAnimation::new(BAR_SPRING)
                                    .with_epsilon(0.00005)
                                    .to(bytes as f32 / capacity.total.max(1) as f32),
                                |segment, width| segment.w(gpui::relative(width.clamp(0., 1.))),
                            )
                    })),
            )
            .child(
                div()
                    .min_h(px(20.))
                    .text_size(px(12.))
                    .text_color(theme.text_muted)
                    .child(if let Some(index) = selected {
                        format!(
                            "{} — {}",
                            label(index),
                            crate::utils::format_size(values[index])
                        )
                    } else if state.running {
                        format!(
                            "Analyzing allocated space… {} files checked",
                            state.summary.files
                        )
                    } else if state.summary.stopped {
                        "Scan stopped. Measured categories are kept.".into()
                    } else {
                        format!(
                            "{} files checked. Select a category to review its largest files.",
                            state.summary.files
                        )
                    }),
            );
        let mut legend = div().flex().flex_col().gap_2();
        for group in (0..9).collect::<Vec<_>>().chunks(3) {
            let mut row = div().flex().gap_3();
            for &index in group {
                row = row.child(
                    theme_button(("storage-legend", index), ButtonLook::Ghost, theme)
                        .flex_1()
                        .min_w_0()
                        .px_1()
                        .rounded(px(6.))
                        .justify_start()
                        .bg(if state.selected == Some(index) {
                            theme.button_hover
                        } else {
                            gpui::transparent_black()
                        })
                        .child(
                            div()
                                .size(px(8.))
                                .rounded(px(2.))
                                .bg(gpui::rgb(COLORS[index])),
                        )
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_color(theme.text_primary)
                                .child(label(index)),
                        )
                        .child(
                            div()
                                .text_color(theme.text_muted)
                                .child(crate::utils::format_size(values[index])),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(state) = &mut this.comfort.storage {
                                state.selected = Some(index);
                            }
                            cx.notify();
                        })),
                );
            }
            legend = legend.child(row);
        }
        card=card.child(legend)
            .child(div().flex().flex_wrap().justify_between().gap_2().items_center()
                .child(div().text_size(px(11.)).text_color(theme.text_muted).child(format!("{} unreadable entries. Unclassified space includes filesystem overhead.",state.summary.unreadable)))
                .child(theme_button("storage-open-volume",ButtonLook::Secondary,theme).child("Browse Volume").on_click(cx.listener(move|this,_,_,cx|{this.comfort.panel=None;this.navigate_to(open_root.clone(),cx);}))))
            .child(div().text_size(px(11.)).text_color(theme.text_muted).child(format!("{} reserved by the filesystem.",crate::utils::format_size(capacity.reserved))))
            .child(div().text_size(px(11.)).text_color(theme.text_muted).child("Categories estimate allocated bytes. Other volumes and symbolic links are skipped."));
        if let Some(error) = &state.error {
            card = card.child(error.clone());
        }
        if let Some(index) = state.selected.filter(|i| *i < 9) {
            card = card.child(
                div()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(format!("{}: largest files", label(index))),
            );
            if state.summary.largest[index].is_empty() {
                card = card.child(div().text_size(px(12.)).text_color(theme.text_muted).child(
                    if state.running {
                        "No files counted in this category yet."
                    } else {
                        "No readable files found in this category."
                    },
                ));
            }
            for (row, (path, bytes)) in state.summary.largest[index].iter().enumerate() {
                let target = path.parent().unwrap_or(path).to_owned();
                card = card.child(
                    theme_button(("storage-file", row), ButtonLook::Ghost, theme)
                        .h(px(32.))
                        .rounded(px(5.))
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.text_primary)
                                .child(path.to_string_lossy().into_owned()),
                        )
                        .child(crate::utils::format_size(*bytes))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.comfort.panel = None;
                            this.navigate_to(target.clone(), cx);
                        })),
                );
            }
            if index == 7 {
                if let Some(path) = dirs::cache_dir().filter(|p| p.is_dir()) {
                    card = card.child(
                        theme_button("storage-review-caches", ButtonLook::Secondary, theme)
                            .child("Review User Caches")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.comfort.panel = None;
                                this.navigate_to(path.clone(), cx);
                            })),
                    );
                }
            }
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(theme.text_muted)
                    .child(subtitle),
            )
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn displayed_segments_never_exceed_capacity() {
        let state = StorageState {
            capacity: Some(disk::Capacity {
                root: "/".into(),
                total: 100,
                used: 60,
                available: 30,
                reserved: 10,
            }),
            summary: disk::Summary {
                bytes: [90; 9],
                ..Default::default()
            },
            running: false,
            error: None,
            hover: None,
            selected: None,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        assert_eq!(sizes(&state).iter().sum::<u64>(), 100);
        assert_eq!(sizes(&state)[0], 60);
    }
    #[test]
    fn width_springs_preserve_total_and_retarget_without_jumping() {
        let mut positions = [0.2, 0.3, 0.5].map(|position| gpui::SpringState {
            position,
            velocity: 0.,
        });
        let mut targets = [0.8, 0.1, 0.1];
        for frame in 0..180 {
            if frame == 12 {
                targets = [0.1, 0.1, 0.8];
            }
            for (state, target) in positions.iter_mut().zip(targets) {
                let previous = state.position;
                *state = BAR_SPRING.step(*state, target, 1. / 60.);
                assert!(state.position >= 0. && state.position <= 1.);
                assert!((state.position - previous).abs() < 0.08);
            }
            assert!(
                (positions.iter().map(|state| state.position).sum::<f32>() - 1.).abs() < 0.0001
            );
        }
        for (state, target) in positions.into_iter().zip(targets) {
            assert!(BAR_SPRING.is_settled(state, target, 0.00005));
        }
    }

    #[test]
    fn texture_tiles_are_small_and_reused_across_width_changes() {
        let first = texture_tile(0);
        let second = texture_tile(0);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(
            first.as_bytes(0).unwrap().len(),
            (TILE_WIDTH * TILE_HEIGHT * 4 * 4) as usize
        );
        assert!(
            first
                .as_bytes(0)
                .unwrap()
                .chunks_exact(4)
                .any(|pixel| pixel[3] > 0)
        );
        assert!(!Arc::ptr_eq(&first, &texture_tile(1)));
    }
}
