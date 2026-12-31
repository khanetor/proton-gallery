use std::collections::HashSet;

use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        h_flex,
        spinner::Spinner,
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use serde_json::json;

use crate::{Gallery, HEADER, drag_area, layout::date_text};

/// Height and width of a photo in the strip at the bottom, with the space around it.
const STRIP: Pixels = px(52.);

impl Gallery {
    pub fn view(&mut self, position: usize, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.show(position, cx);
    }

    /// Shows a photo large, and gets the ones next to it ready.
    fn show(&mut self, position: usize, cx: &mut Context<Self>) {
        let count = self.shown.len();
        let neighbours = [Some(position), position.checked_add(1), position.checked_sub(1)];
        for position in neighbours.into_iter().flatten().filter(|position| *position < count) {
            let uid = self.uid(position);
            if !self.previews.contains_key(&uid) {
                self.send(json!({ "cmd": "preview", "uid": uid }));
            }
        }
        self.viewing = Some(self.uid(position));
        cx.notify();
    }

    fn position_of(&self, uid: &SharedString) -> Option<usize> {
        self.shown.iter().position(|&i| self.photos[i].uid == *uid)
    }

    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let position = self.viewing.as_ref().and_then(|uid| self.position_of(uid));
        let next = position.and_then(|position| if forward { Some(position + 1) } else { position.checked_sub(1) });
        if let Some(next) = next.filter(|next| *next < self.shown.len()) {
            self.show(next, cx);
        }
    }

    /// Goes back to the grid, at the photo that was open.
    pub fn close_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some(position) = self.viewing.take().and_then(|uid| self.position_of(&uid)) {
            let row = self.layout.row_of(position);
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        cx.notify();
    }

    pub fn render_viewer(&mut self, uid: &SharedString, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(position) = self.position_of(uid) else {
            return div();
        };
        let photo = &self.photos[self.shown[position]];
        let title = photo.name.clone();
        let when = format!("{} at {}", date_text(&photo.day), photo.time);
        let video = photo.video;

        let fits = (window.viewport_size().width / STRIP) as usize;
        let first = position.saturating_sub(fits / 2);
        let strip = first..self.shown.len().min(position + fits / 2 + 1);
        let uids: HashSet<_> = strip.clone().map(|position| self.uid(position)).collect();
        self.load_thumbs(uids.into_iter());

        let preview = self.previews.get(uid);
        let loading = preview.is_none();
        let image = preview.or_else(|| self.thumbs.get(uid)).cloned().flatten();
        let last = self.shown.len() - 1;

        v_flex()
            .size_full()
            .bg(rgb(0x0b0b0c))
            .text_color(white())
            .child(
                h_flex()
                    .h(HEADER)
                    .flex_none()
                    .pr_3()
                    .gap_1()
                    // Leaves room for the window buttons of a Mac.
                    .pl(if cfg!(target_os = "macos") { px(88.) } else { px(12.) })
                    .child(
                        dark_button("back", IconName::ArrowLeft, "Back to photos", cx)
                            .on_click(cx.listener(|this, _, window, cx| this.close_viewer(window, cx))),
                    )
                    .child(
                        drag_area(v_flex().flex_1().min_w_0().h_full().justify_center().pl_2())
                            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(when))
                            .child(
                                div().truncate().text_xs().text_color(white().opacity(0.65)).child(if video {
                                    format!("{title} (still image, videos do not play yet)").into()
                                } else {
                                    title
                                }),
                            ),
                    )
                    .when(loading, |bar| bar.child(Spinner::new().small().color(white())))
                    .child(
                        dark_button("adjust-date", IconName::CalendarClock, "Adjust date", cx)
                            .on_click(cx.listener(|this, _, window, cx| this.open_date_dialog(window, cx))),
                    )
                    .child(self.album_menu(dark_button("add-to-album", IconName::FolderPlus, "Add to album", cx), cx)),
            )
            .child(
                div()
                    .group("stage")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .map(|stage| match image {
                        Some(path) => stage.child(
                            img(path).image_cache(&self.images).absolute().inset_0().size_full().object_fit(ObjectFit::Contain),
                        ),
                        None if loading => stage,
                        None => stage.child(
                            div().absolute().inset_0().flex().items_center().justify_center()
                                .text_color(white().opacity(0.65)).child("Proton has no preview of this file"),
                        ),
                    })
                    .when(position > 0, |stage| {
                        stage.child(
                            side(div().left(px(16.))).child(
                                dark_button("previous", IconName::ChevronLeft, "Previous", cx)
                                    .size(px(44.))
                                    .rounded_full()
                                    .bg(black().opacity(0.45))
                                    .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
                            ),
                        )
                    })
                    .when(position < last, |stage| {
                        stage.child(
                            side(div().right(px(16.))).child(
                                dark_button("next", IconName::ChevronRight, "Next", cx)
                                    .size(px(44.))
                                    .rounded_full()
                                    .bg(black().opacity(0.45))
                                    .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
                            ),
                        )
                    }),
            )
            .child(
                h_flex().flex_none().h(px(76.)).justify_center().gap(px(4.)).overflow_hidden().children(strip.map(|other| {
                    let current = other == position;
                    div()
                        .id(("strip", other))
                        .role(Role::Button)
                        .aria_label(self.photos[self.shown[other]].name.clone())
                        .flex_none()
                        .size(if current { px(60.) } else { STRIP - px(4.) })
                        .rounded(px(4.))
                        .overflow_hidden()
                        .cursor_pointer()
                        .bg(white().opacity(0.08))
                        .map(|frame| if current { frame.border_2().border_color(white()) } else { frame.opacity(0.6) })
                        .hover(|frame| frame.opacity(1.))
                        .children(self.thumb(&self.uid(other)))
                        .on_click(cx.listener(move |this, _, _, cx| this.show(other, cx)))
                })),
            )
    }
}

/// Centers a button at the side of the photo. It appears when the pointer is over the photo.
fn side(place: Div) -> Div {
    place.absolute().top_0().bottom_0().flex().items_center().invisible().group_hover("stage", |button| button.visible())
}

fn dark_button(id: &'static str, icon: IconName, name: &'static str, cx: &App) -> Button {
    let style = ButtonCustomVariant::new(cx)
        .color(transparent_black())
        .foreground(white())
        .hover(white().opacity(0.16))
        .active(white().opacity(0.26));
    Button::new(id).custom(style).icon(Icon::new(icon)).tooltip(name).accessibility_label(name)
}
