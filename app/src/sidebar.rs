use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        h_flex,
        spinner::Spinner,
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};

use crate::{Gallery, HEADER, SIDEBAR, Section, drag_area, number};

impl Gallery {
    pub fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let undated = self.photos.iter().filter(|photo| photo.undated).count();
        let icon = |name| Icon::new(name).size(px(18.)).text_color(cx.theme().primary).into_any_element();
        let library = [
            (Section::All, icon(IconName::Images), "Photos", self.photos.len()),
            (Section::Undated, icon(IconName::CalendarX2), "Missing dates", undated),
        ];
        let library = library.map(|(section, icon, name, count)| self.render_link(section, icon, name.into(), count, cx));
        let albums: Vec<_> = self
            .albums
            .iter()
            .map(|album| {
                let cover = div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .flex_none()
                    .rounded(px(6.))
                    .overflow_hidden()
                    .bg(cx.theme().muted)
                    .map(|frame| match album.cover.as_ref().and_then(|uid| self.thumb(uid)) {
                        Some(image) => frame.child(image.rounded(px(6.))),
                        None => frame.child(Icon::new(IconName::Image).small().text_color(cx.theme().muted_foreground)),
                    });
                let section = Section::Album(album.uid.clone());
                self.render_link(section, cover.into_any_element(), album.name.clone(), album.count, cx)
            })
            .collect();
        let heading = |text: &'static str| {
            div().px_2().pt_4().pb_1().text_xs().font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().muted_foreground).child(text)
        };

        v_flex()
            .w(SIDEBAR)
            .h_full()
            .flex_none()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().border)
            .child(drag_area(div().h(HEADER).flex_none()))
            .child(
                v_flex()
                    .id("sections")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_4()
                    .gap(px(2.))
                    .children(library)
                    .child(heading("Albums"))
                    .children(albums)
                    .when(self.albums_loaded && self.albums.is_empty(), |list| {
                        list.child(
                            div().px_2().text_sm().text_color(cx.theme().muted_foreground)
                                .child("Select photos to make your first album."),
                        )
                    }),
            )
            .when(!self.status.is_empty(), |sidebar| {
                sidebar.child(
                    h_flex()
                        .p_3()
                        .gap_2()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .when(self.helper.is_some(), |line| line.child(Spinner::new().xsmall()))
                        .child(self.status.clone()),
                )
            })
    }

    fn render_link(
        &self,
        section: Section,
        icon: AnyElement,
        name: SharedString,
        count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let open = self.section == section;
        let id = match &section {
            Section::All => "all".into(),
            Section::Undated => "undated".into(),
            Section::Album(uid) => uid.clone(),
        };
        let accent = cx.theme().primary.opacity(0.14);
        let style = ButtonCustomVariant::new(cx).color(accent).hover(accent).active(accent).foreground(cx.theme().foreground);
        Button::new(id)
            .map(|link| if open { link.custom(style).bg(accent) } else { link.ghost() })
            .w_full()
            .h(px(36.))
            .px_2()
            .accessibility_label(name.clone())
            .child(
                h_flex()
                    .w(SIDEBAR - px(32.))
                    .gap_2()
                    .text_sm()
                    .child(h_flex().w(px(28.)).flex_none().justify_center().child(icon))
                    .child(
                        div().flex_1().min_w_0().truncate()
                            .when(open, |name| name.font_weight(FontWeight::SEMIBOLD)).child(name),
                    )
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(number(count))),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open(section.clone(), window, cx)))
    }
}
