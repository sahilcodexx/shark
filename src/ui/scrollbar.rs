//! Shared vertical scroll rail for native and virtual lists.
use super::*;
use std::{cell::Cell, rc::Rc};

pub(super) struct ScrollDrag {
    handle: gpui::ScrollHandle,
    bounds: gpui::Bounds<gpui::Pixels>,
    grip: f32,
    content_height: Option<f32>,
}

fn geometry(viewport: f32, maximum: f32, offset: f32) -> Option<(f32, f32)> {
    if viewport <= 0. || maximum <= 0. {
        return None;
    }
    let thumb = (viewport * viewport / (viewport + maximum))
        .max(32.)
        .min(viewport);
    Some((
        thumb,
        (-offset / maximum).clamp(0., 1.) * (viewport - thumb),
    ))
}

fn effective_max(viewport: f32, handle: &gpui::ScrollHandle, content_height: Option<f32>) -> f32 {
    match content_height {
        Some(total) => (total - viewport).max(0.),
        None => f32::from(handle.max_offset().y).max(0.),
    }
}

impl MainWindow {
    pub(super) fn scroll_region(
        &self,
        id: &'static str,
        content: AnyElement,
        handle: gpui::ScrollHandle,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Div {
        self.scroll_region_sized(id, content, handle, None, theme, cx)
    }

    pub(super) fn scroll_region_sized(
        &self,
        id: &'static str,
        content: AnyElement,
        handle: gpui::ScrollHandle,
        content_height: Option<f32>,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Div {
        let bounds = Rc::new(Cell::new(None::<gpui::Bounds<gpui::Pixels>>));
        let measured = bounds.clone();
        let painted = handle.clone();
        let color: gpui::Hsla = if theme.is_dark {
            gpui::rgba(0xffffff66).into()
        } else {
            gpui::rgba(0x00000055).into()
        };
        let border: gpui::Hsla = if theme.is_dark {
            gpui::rgba(0x00000033).into()
        } else {
            gpui::rgba(0xffffff44).into()
        };
        div()
            .relative()
            .flex_shrink_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(content)
            .child(
                div()
                    .id(id)
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(18.))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            let Some(bounds) = bounds.get() else {
                                return;
                            };
                            let viewport = f32::from(bounds.size.height);
                            let maximum = effective_max(viewport, &handle, content_height);
                            let Some((thumb, top)) = geometry(
                                viewport,
                                maximum,
                                f32::from(handle.offset().y),
                            ) else {
                                return;
                            };
                            let pointer = f32::from(event.position.y - bounds.top());
                            let grip = if pointer >= top && pointer <= top + thumb {
                                pointer - top
                            } else {
                                thumb / 2.
                            };
                            this.scrollbar_drag = Some(ScrollDrag {
                                handle: handle.clone(),
                                bounds,
                                grip,
                                content_height,
                            });
                            this.move_scrollbar(event.position, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        gpui::canvas(
                            move |bounds, _, _| measured.set(Some(bounds)),
                            move |bounds, _, window, _| {
                                let viewport = f32::from(bounds.size.height);
                                let maximum = effective_max(viewport, &painted, content_height);
                                let Some((thumb, top)) = geometry(
                                    viewport,
                                    maximum,
                                    f32::from(painted.offset().y),
                                ) else {
                                    return;
                                };
                                let rect = gpui::Bounds::new(
                                    gpui::point(bounds.left() + px(9.), bounds.top() + px(top + 2.)),
                                    gpui::size(px(6.), px((thumb - 4.).max(24.))),
                                );
                                let mut quad = gpui::fill(rect, color);
                                quad.corner_radii = px(3.).into();
                                quad.border_widths = px(0.5).into();
                                quad.border_color = border;
                                window.paint_quad(quad);
                            },
                        )
                        .size_full(),
                    ),
            )
    }

    pub(super) fn move_scrollbar(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = &self.scrollbar_drag else {
            return;
        };
        let viewport = f32::from(drag.bounds.size.height);
        let maximum = effective_max(viewport, &drag.handle, drag.content_height);
        let Some((thumb, _)) = geometry(viewport, maximum, 0.) else {
            return;
        };
        let travel = viewport - thumb;
        if travel > 0. {
            let offset = ((f32::from(position.y - drag.bounds.top()) - drag.grip) / travel)
                .clamp(0., 1.)
                * maximum;
            drag.handle
                .set_offset(gpui::point(drag.handle.offset().x, px(-offset)));
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::geometry;
    #[test]
    fn thumb_is_bounded_and_reaches_both_ends() {
        assert!(geometry(100., 0., 0.).is_none());
        assert_eq!(geometry(100., 100., 0.), Some((50., 0.)));
        assert_eq!(geometry(100., 100., -100.), Some((50., 50.)));
        assert_eq!(geometry(10., 1000., -1000.), Some((10., 0.)));
        assert_eq!(geometry(100., 100., -500.), Some((50., 50.)));
    }
}
