//! Dragging photos to another time.

use std::{collections::HashSet, path::Path, sync::Arc};

use gpui_kit::{
    component::{ActiveTheme, WindowExt, h_flex, v_flex},
    prelude::FluentBuilder,
    *,
};
use serde_json::{Value, json};

use crate::{
    Gallery, ZOOM,
    grid::{MARGIN, TIMELINE},
    layout::{Layout, date_text},
    number,
};

/// How close to the top or bottom the pointer makes the grid scroll, and by how much per frame at most.
const EDGE: Pixels = px(70.);
const EDGE_SPEED: f32 = 12.;
/// Moving more photos than this asks first, because it takes a while.
const MANY: usize = 50;

/// What GPUI carries along: the photo under the pointer.
pub struct Dragged(pub SharedString);

pub struct Drag {
    pub uids: HashSet<SharedString>,
    grabbed: SharedString,
    /// The whole library for the timeline, when the grid shows only some of it.
    pub library: Option<Layout>,
    pub place: Option<Place>,
    pub scroll: Pixels,
}

/// Right before or after a photo.
#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    /// Position in `Gallery::photos`.
    pub photo: usize,
    pub newer: bool,
}

impl Gallery {
    /// Starts to drag a photo, with all selected ones if it is among them. Returns what to show at the pointer.
    pub fn start_drag(&mut self, grabbed: &SharedString, offset: Point<Pixels>, cx: &mut Context<Self>) -> Entity<Preview> {
        let uids = if self.selected.contains(grabbed) {
            self.selected.clone()
        } else {
            HashSet::from([grabbed.clone()])
        };
        let filtered = self.shown.len() != self.photos.len();
        let library = filtered.then(|| {
            let days = self.photos.iter().map(|photo| photo.day.as_ref());
            Layout::new(days, self.width, px(ZOOM[self.zoom]))
        });

        let others = uids.iter().filter(|uid| *uid != grabbed);
        let images = std::iter::once(grabbed).chain(others).filter_map(|uid| self.thumbs.get(uid)?.clone());
        let images = images.take(3).collect();
        let (count, gallery) = (uids.len(), cx.weak_entity());
        self.drag = Some(Drag { uids, grabbed: grabbed.clone(), library, place: None, scroll: px(0.) });
        cx.new(|_| Preview { gallery, images, count, offset })
    }

    /// Finds the place under the pointer. `bounds` is the grid with the timeline at its right edge.
    pub fn drag_to(&mut self, pointer: Point<Pixels>, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let at = pointer - bounds.origin;
        let height = bounds.size.height;
        let on_timeline = at.x >= bounds.size.width - TIMELINE;
        let mut scroll = px(0.);

        let place = if !bounds.contains(&pointer) {
            None
        } else if on_timeline {
            let (layout, whole) = self.timeline_layout();
            let row = layout.row_at(layout.height * (at.y / height));
            let first = layout.rows.get(row).map(|row| row.photos().start);
            if !whole {
                self.scrub(at.y, height, cx);
            }
            first.map(|first| Place { photo: if whole { first } else { self.shown[first] }, newer: false })
        } else {
            let near = |distance: Pixels| EDGE_SPEED * (1. - distance / EDGE).clamp(0., 1.);
            scroll = px(near(height - at.y) - near(at.y));
            let scrolled = -self.scroll.base_handle().offset().y;
            self.layout
                .spot(at.x - MARGIN, at.y + scrolled)
                .map(|(position, newer)| Place { photo: self.shown[position], newer })
        };

        self.timeline_hover = (on_timeline && place.is_some()).then_some(at.y);
        if let Some(drag) = &mut self.drag {
            drag.place = place.filter(|place| !drag.uids.contains(&self.photos[place.photo].uid));
            drag.scroll = scroll;
        }
        cx.notify();
    }

    /// Keeps scrolling while photos are held near the top or bottom, and tidies up after the drag.
    pub fn follow_drag(&mut self, window: &Window, cx: &App) {
        if !cx.has_active_drag() {
            self.drag = None;
        }
        let Some(scroll) = self.drag.as_ref().map(|drag| drag.scroll).filter(|scroll| *scroll != px(0.)) else {
            return;
        };
        let handle = self.scroll.base_handle();
        let furthest = -(self.layout.height - handle.bounds().size.height).max(px(0.));
        let top = (handle.offset().y - scroll).clamp(furthest, px(0.));
        if top != handle.offset().y {
            handle.set_offset(point(px(0.), top));
            self.kept_top = None;
            window.request_animation_frame();
        }
    }

    pub fn drop_photos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.timeline_hover = None;
        cx.notify();
        let Some(Drag { uids, grabbed, place: Some(place), .. }) = self.drag.take() else {
            return;
        };
        let next = &self.photos[place.photo];
        let day = date_text(&next.day);
        let request = json!({
            "cmd": "moveDates",
            "uids": uids,
            "grabbed": grabbed,
            "next": next.uid,
            "side": if place.newer { "newer" } else { "older" },
        });
        if uids.len() <= MANY {
            self.move_dates(request);
            return;
        }

        let gallery = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (gallery, request) = (gallery.clone(), request.clone());
            alert
                .title(format!("Move {} photos to {day}?", number(uids.len())))
                .description("The photo you dragged gets this date and the others go with it. This can take a few minutes, and you can undo it.")
                .ok_text("Move")
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let _ = gallery.update(cx, |this, _| this.move_dates(request.clone()));
                    true
                })
        });
    }

    fn move_dates(&mut self, request: Value) {
        self.status = "Changing dates...".into();
        self.send(request);
    }

    pub fn cancel_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.timeline_hover = None;
        cx.stop_active_drag(window)
    }

    /// The layout behind the timeline, and whether it is the whole library instead of the photos shown.
    pub fn timeline_layout(&self) -> (&Layout, bool) {
        match self.drag.as_ref().and_then(|drag| drag.library.as_ref()) {
            Some(library) => (library, true),
            None => (&self.layout, false),
        }
    }
}

/// The dragged photos next to the pointer, with the date they would get.
pub struct Preview {
    gallery: WeakEntity<Gallery>,
    images: Vec<Arc<Path>>,
    count: usize,
    /// Where in the tile it was grabbed. GPUI draws the preview as if it was the tile.
    offset: Point<Pixels>,
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Stay inside the window: to the left of the pointer over the timeline, above it near the bottom.
        let (pointer, window) = (window.mouse_position(), window.viewport_size());
        let left = if pointer.x > window.width - px(230.) { px(-250.) } else { px(14.) };
        let top = if pointer.y > window.height - px(150.) { px(-140.) } else { px(10.) };
        let date = self.gallery.upgrade().and_then(|gallery| {
            let gallery = gallery.read(cx);
            let place = gallery.drag.as_ref()?.place?;
            Some(date_text(&gallery.photos[place.photo].day))
        });
        let images = self.gallery.upgrade().map(|gallery| gallery.read(cx).images.clone());
        let last = self.images.len().saturating_sub(1);
        let stack = v_flex()
            .absolute()
            .top(self.offset.y + top)
            .left(self.offset.x + left)
            .w(px(230.))
            .map(|stack| if left < px(0.) { stack.items_end() } else { stack.items_start() })
            .gap_2()
            .child(
                div()
                    .relative()
                    .size(px(84.))
                    .children(self.images.iter().enumerate().rev().map(|(i, path)| {
                        let shift = px(6. * i as f32);
                        div().absolute().top(shift).left(shift).size(px(72.)).rounded(px(6.)).overflow_hidden()
                            .border_2().border_color(white()).shadow_md().bg(cx.theme().muted)
                            .child(
                                img(path.clone())
                                    .when_some(images.as_ref(), |image, images| image.image_cache(images))
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .rounded(px(4.)),
                            )
                    }))
                    .when(self.count > 1, |stack| {
                        stack.child(
                            h_flex().absolute().top(px(-8.)).left(px(58. + 6. * last as f32)).h(px(22.)).px_2()
                                .rounded_full().bg(cx.theme().danger).text_color(white()).text_xs()
                                .font_weight(FontWeight::SEMIBOLD).child(number(self.count)),
                        )
                    }),
            )
            .child(
                h_flex().child(
                    div()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .shadow_md()
                        .text_sm()
                        .whitespace_nowrap()
                        .map(|label| match date {
                            Some(date) => label.bg(cx.theme().primary).text_color(white()).child(date),
                            None => label.bg(cx.theme().popover).text_color(cx.theme().popover_foreground)
                                .child("Drop next to a photo or on a year"),
                        }),
                ),
            );
        div().child(stack)
    }
}
