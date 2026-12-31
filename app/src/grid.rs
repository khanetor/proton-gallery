use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
        v_flex, v_virtual_list,
    },
    prelude::FluentBuilder,
    *,
};
use serde_json::json;

use crate::{
    Gallery, HEADER, Section, ZOOM, drag_area, icon_button,
    layout::{GAP, Row, date_text, range_text},
    moving::Dragged,
    number,
};

pub const MARGIN: Pixels = px(16.);
/// Width of the timeline at the right edge.
pub const TIMELINE: Pixels = px(60.);

impl Gallery {
    pub fn render_main(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = v_flex().flex_1().min_w_0().h_full();
        let page = if self.selected.is_empty() {
            page.child(self.render_header(cx))
        } else {
            page.child(self.render_selection_bar(cx))
        };
        if self.shown.is_empty() {
            page.child(self.render_empty(cx))
        } else {
            page.child(self.render_grid(window, cx))
        }
    }

    fn title(&self) -> SharedString {
        match &self.section {
            Section::All => "Photos".into(),
            Section::Undated => "Missing dates".into(),
            Section::Album(uid) => {
                self.albums.iter().find(|album| album.uid == *uid).map(|album| album.name.clone()).unwrap_or_default()
            }
        }
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let subtitle = match (self.shown.as_slice(), &self.section) {
            ([], _) => String::new(),
            (_, Section::Undated) => "The file has no date, so these show the day of upload. Drag them to where they belong.".into(),
            ([first, .., last], _) => format!(
                "{} photos, {}",
                number(self.shown.len()),
                range_text(&self.photos[*last].day, &self.photos[*first].day),
            ),
            ([only], _) => format!("1 photo, {}", date_text(&self.photos[*only].day)),
        };
        h_flex()
            .h(HEADER)
            .flex_none()
            .px(MARGIN)
            .gap_1()
            .child(
                drag_area(v_flex().flex_1().min_w_0().h_full().justify_center())
                    .child(div().truncate().text_lg().line_height(relative(1.2)).font_weight(FontWeight::BOLD).child(self.title()))
                    .child(div().truncate().text_xs().text_color(cx.theme().muted_foreground).child(subtitle)),
            )
            .child(
                icon_button("zoom-out", IconName::ZoomOut, "Smaller photos")
                    .disabled(self.zoom == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(-1, cx))),
            )
            .child(
                icon_button("zoom-in", IconName::ZoomIn, "Larger photos")
                    .disabled(self.zoom == ZOOM.len() - 1)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1, cx))),
            )
            .child(
                icon_button("undo", IconName::Undo2, "Undo the last date change")
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_undo(window, cx))),
            )
            .child(
                div().w(px(210.)).ml_2().child(
                    Input::new(&self.search)
                        .prefix(Icon::new(IconName::Search).small().text_color(cx.theme().muted_foreground))
                        .cleanable(true),
                ),
            )
    }

    fn render_selection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut days = self
            .shown
            .iter()
            .map(|&i| &self.photos[i])
            .filter(|photo| self.selected.contains(&photo.uid))
            .map(|photo| &photo.day);
        let newest = days.next();
        let oldest = days.last().or(newest);
        let dates = oldest.zip(newest).map(|(oldest, newest)| range_text(oldest, newest)).unwrap_or_default();
        h_flex()
            .h(HEADER)
            .flex_none()
            .px(MARGIN)
            .gap_2()
            .bg(cx.theme().primary.opacity(0.1))
            .child(icon_button("clear", IconName::X, "Clear selection").on_click(cx.listener(|this, _, _, cx| {
                this.selected.clear();
                cx.notify();
            })))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{} selected", number(self.selected.len()))))
                    .child(div().truncate().text_xs().text_color(cx.theme().muted_foreground).child(dates)),
            )
            .children(match &self.section {
                Section::Album(uid) => {
                    let uid = uid.clone();
                    Some(
                        Button::new("remove-from-album")
                            .ghost()
                            .icon(Icon::new(IconName::FolderMinus))
                            .label("Remove from album")
                            .tooltip("The photos stay in your library")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change_album(json!({ "cmd": "removeFromAlbum", "uid": uid }), cx);
                            })),
                    )
                }
                _ => None,
            })
            .child(self.album_menu(
                Button::new("add-to-album").ghost().icon(Icon::new(IconName::FolderPlus)).label("Add to album"),
                cx,
            ))
            .child(
                Button::new("adjust-date")
                    .primary()
                    .icon(Icon::new(IconName::CalendarClock))
                    .label("Adjust date")
                    .on_click(cx.listener(|this, _, window, cx| this.open_date_dialog(window, cx))),
            )
    }

    /// Opens a menu with all albums under `button`.
    pub fn album_menu(&self, button: Button, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let gallery = cx.weak_entity();
        let albums = self.albums.clone();
        button.dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let create = gallery.clone();
            let menu = menu.scrollable(true).max_h(px(420.)).item(
                PopupMenuItem::new("New album...").icon(Icon::new(IconName::Plus)).on_click(move |_, window, cx| {
                    let _ = create.update(cx, |this, cx| this.open_album_dialog(window, cx));
                }),
            );
            let menu = if albums.is_empty() { menu } else { menu.separator() };
            albums.iter().fold(menu, |menu, album| {
                let (gallery, uid) = (gallery.clone(), album.uid.clone());
                menu.item(PopupMenuItem::new(album.name.clone()).on_click(move |_, _, cx| {
                    let request = json!({ "cmd": "addToAlbum", "uid": uid });
                    let _ = gallery.update(cx, |this, cx| this.change_album(request, cx));
                }))
            })
        })
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let query = self.search.read(cx).value();
        let (icon, text) = match &self.section {
            _ if !query.is_empty() => (IconName::Search, format!("No file names contain \"{query}\"")),
            Section::Album(uid) if !self.album_photos.contains_key(uid) => (IconName::Images, "Opening album...".into()),
            Section::Album(_) => (IconName::Images, "This album is empty. Select photos and choose Add to album.".into()),
            Section::Undated => (IconName::CircleCheck, "Every photo has a date".into()),
            Section::All => (IconName::Images, "No photos yet".into()),
        };
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(icon).size(px(40.)))
            .child(text)
    }

    fn render_grid(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .on_scroll(cx.listener(|this, _, _, _| this.kept_top = None))
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<Dragged>, _, cx| {
                this.drag_to(event.event.position, event.bounds, cx);
            }))
            .on_drop(cx.listener(|this, _: &Dragged, window, cx| this.drop_photos(window, cx)))
            .child(
                v_virtual_list(cx.entity(), "grid", self.layout.sizes.clone(), |this, range, _, cx| {
                    let uids: Vec<_> = this.layout.rows[range.clone()]
                        .iter()
                        .filter_map(|row| match row {
                            Row::Photos(photos) => Some(photos.clone()),
                            Row::Month { .. } => None,
                        })
                        .flatten()
                        .map(|position| this.uid(position))
                        .collect();
                    this.load_thumbs(uids.into_iter());
                    range.map(|row| this.render_row(row, cx)).collect()
                })
                .track_scroll(&self.scroll)
                .pl(MARGIN),
            )
            .children(self.render_timeline(window.viewport_size().height - HEADER, cx))
    }

    fn render_row(&self, row: usize, cx: &mut Context<Self>) -> Div {
        match &self.layout.rows[row] {
            Row::Photos(photos) => {
                h_flex().h(self.layout.tile + GAP).gap(GAP).items_start().children(photos.clone().map(|position| self.render_tile(position, cx)))
            }
            Row::Month { label, photos } => {
                let photos = photos.clone();
                let all = photos.clone().all(|position| self.selected.contains(&self.uid(position)));
                h_flex()
                    .group("month")
                    .h(self.layout.sizes[row].height)
                    .pt_4()
                    .gap_2()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(label.clone()))
                    .child(div().text_sm().text_color(cx.theme().muted_foreground).child(number(photos.len())))
                    .child(
                        div().when(!all, |button| button.invisible()).group_hover("month", |button| button.visible()).child(
                            Button::new(("select-month", row))
                                .ghost()
                                .small()
                                .text_color(cx.theme().primary)
                                .label(if all { "Deselect" } else { "Select all" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    window.focus(&this.focus, cx);
                                    for position in photos.clone() {
                                        let uid = this.uid(position);
                                        if all {
                                            this.selected.remove(&uid);
                                        } else {
                                            this.selected.insert(uid);
                                        }
                                    }
                                    cx.notify();
                                })),
                        ),
                    )
            }
        }
    }

    fn render_tile(&self, position: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let photo = &self.photos[self.shown[position]];
        let selected = self.selected.contains(&photo.uid);
        let picking = !self.selected.is_empty();
        let thumb = self.thumb(&photo.uid);
        let no_thumb = matches!(self.thumbs.get(&photo.uid), Some(None));
        let accent = cx.theme().primary;
        let drag = self.drag.as_ref();
        let dragged = drag.is_some_and(|drag| drag.uids.contains(&photo.uid));
        let drop_side = drag.and_then(|drag| drag.place).filter(|place| place.photo == self.shown[position]).map(|place| place.newer);

        let check = div()
            .id(("check", position))
            .role(Role::CheckBox)
            .aria_label(format!("Select {}", photo.name))
            .aria_selected(selected)
            .absolute()
            .top(px(8.))
            .left(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded_full()
            .border_2()
            .border_color(white())
            .bg(black().opacity(0.25))
            .map(|check| {
                if selected {
                    check.bg(accent).child(Icon::new(IconName::Check).small().text_color(white()))
                } else if picking {
                    check.hover(|check| check.bg(black().opacity(0.5)))
                } else {
                    check.invisible().group_hover("tile", |check| check.visible())
                }
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.pick(position, event.modifiers().shift, window, cx);
            }));

        div()
            .id(("photo", position))
            .group("tile")
            .role(Role::Button)
            .aria_label(photo.name.clone())
            .relative()
            .flex_none()
            .size(self.layout.tile)
            .rounded(px(4.))
            .cursor_pointer()
            .bg(if selected { accent.opacity(0.18) } else { cx.theme().muted })
            .when(selected, |tile| tile.p(px(10.)))
            .child(
                div()
                    .relative()
                    .size_full()
                    .rounded(px(4.))
                    .overflow_hidden()
                    .children(thumb.map(|image| image.rounded(px(4.))))
                    .when(no_thumb, |frame| {
                        frame.p_2().text_xs().text_color(cx.theme().muted_foreground).child(photo.name.clone())
                    })
                    .child(
                        div().absolute().inset_0().rounded(px(4.)).invisible()
                            .group_hover("tile", |shade| shade.visible())
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(black().opacity(0.35), 0.),
                                linear_color_stop(black().opacity(0.), 0.4),
                            )),
                    )
                    .when(photo.video, |frame| {
                        frame.child(
                            div()
                                .absolute()
                                .bottom(px(6.))
                                .right(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(22.))
                                .rounded_full()
                                .bg(black().opacity(0.55))
                                .child(Icon::new(IconName::Play).xsmall().text_color(white())),
                        )
                    }),
            )
            .child(check)
            .when(dragged, |tile| tile.opacity(0.35))
            .children(drop_side.map(|newer| {
                div().absolute().top_0().bottom_0().w(GAP).rounded_full().bg(accent)
                    .map(|line| if newer { line.left(-GAP) } else { line.right(-GAP) })
            }))
            .on_drag(Dragged(photo.uid.clone()), {
                let gallery = cx.entity();
                move |Dragged(uid), offset, _, cx| gallery.update(cx, |this, cx| this.start_drag(uid, offset, cx))
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let modifiers = event.modifiers();
                if modifiers.shift || modifiers.secondary(cx) || !this.selected.is_empty() {
                    this.pick(position, modifiers.shift, window, cx);
                } else {
                    this.view(position, window, cx);
                }
            }))
    }

    /// Years along the right edge, spaced by how many photos they have. Click or drag to go there.
    fn render_timeline(&self, height: Pixels, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (layout, whole) = self.timeline_layout();
        let content = layout.height;
        if content <= height {
            return None;
        }
        let place = |y: Pixels| height * (y / content);
        let mut next_free = px(6.);
        let years: Vec<_> = layout
            .years
            .iter()
            .filter_map(|(year, row)| {
                let y = place(layout.tops[*row]).max(px(6.));
                (y >= next_free && y < height - px(16.)).then(|| {
                    next_free = y + px(20.);
                    div().absolute().top(y).right(px(14.)).text_xs().text_color(cx.theme().muted_foreground).child(year.clone())
                })
            })
            .collect();

        let now = -self.scroll.base_handle().offset().y;
        // Dragged photos already show their date.
        let bubble = self.timeline_hover.filter(|_| self.drag.is_none()).map(|y| {
            let row = layout.row_at(content * (y / height));
            div()
                .absolute()
                .top((y - px(14.)).clamp(px(0.), height - px(28.)))
                .right(TIMELINE - px(4.))
                .px_3()
                .h(px(28.))
                .flex()
                .items_center()
                .rounded_full()
                .shadow_md()
                .bg(cx.theme().primary)
                .text_color(white())
                .text_sm()
                .whitespace_nowrap()
                .child(layout.month_of(row))
        });

        Some(
            div()
                .id("timeline")
                .absolute()
                .top_0()
                .right_0()
                .w(TIMELINE)
                .h(height)
                .cursor_pointer()
                .when(self.drag.is_some(), |timeline| timeline.bg(cx.theme().primary.opacity(0.1)))
                .children(years)
                .children((!whole).then(||
                    div().absolute().top(place(now).min(height - px(3.))).right_0().w(px(34.)).h(px(3.))
                        .rounded_full().bg(cx.theme().primary),
                ))
                .children(self.timeline_hover.map(|y| div().absolute().top(y).right_0().w(px(34.)).h(px(1.)).bg(cx.theme().primary)))
                .children(bubble)
                .on_hover(cx.listener(|this, inside, _, cx| {
                    if !inside {
                        this.timeline_hover = None;
                        cx.notify();
                    }
                }))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.scrubbing = true;
                    this.scrub(event.position.y - HEADER, height, cx);
                }))
                .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                    let y = event.position.y - HEADER;
                    this.scrubbing &= event.dragging();
                    if this.scrubbing {
                        this.scrub(y, height, cx);
                    }
                    this.timeline_hover = Some(y);
                    cx.notify();
                })),
        )
    }

    pub fn scrub(&mut self, y: Pixels, height: Pixels, cx: &mut Context<Self>) {
        self.kept_top = None;
        let content = self.layout.height;
        let top = (content * (y / height)).clamp(px(0.), content - height);
        self.scroll.base_handle().set_offset(point(px(0.), -top));
        cx.notify();
    }
}
