use gpui_kit::{
    component::{
        ActiveTheme, Disableable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        radio::{Radio, RadioGroup},
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use serde_json::json;

use crate::{Gallery, layout::date_text, number};

impl Gallery {
    pub fn open_date_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let uids = self.targets();
        // Photos are sorted newest first.
        let Some(earliest) = self.photos.iter().rfind(|photo| uids.contains(&photo.uid)) else {
            return;
        };
        let now = format!("{} {}", earliest.day, earliest.time);
        let summary = if uids.len() == 1 {
            format!("Now {} at {}", date_text(&earliest.day), earliest.time)
        } else {
            format!("{} photos, the earliest from {} at {}", number(uids.len()), date_text(&earliest.day), earliest.time)
        };

        let gallery = cx.weak_entity();
        let dialog = cx.new(|cx| DateDialog::new(gallery, uids, now, summary, window, cx));
        let field = dialog.read(cx).date.clone();
        let content = dialog.clone();
        let id = window.open_dialog(cx, move |panel, _, _| {
            let dialog = content.clone();
            panel.title("Adjust date").w(px(440.)).child(content.clone()).on_ok(move |_, _, cx| {
                dialog.update(cx, |dialog, cx| dialog.submit(cx));
                // Stays open until the helper accepts the date.
                false
            })
        });
        field.update(cx, |field, cx| field.focus(window, cx));
        self.date_dialog = Some((id, dialog));
    }

    pub fn open_album_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.targets().len();
        let gallery = cx.weak_entity();
        let dialog = cx.new(|cx| AlbumDialog::new(gallery, count, window, cx));
        let field = dialog.read(cx).name.clone();
        window.open_dialog(cx, move |panel, _, _| {
            let content = dialog.clone();
            panel
                .title("New album")
                .w(px(400.))
                .child(dialog.clone())
                .on_ok(move |_, _, cx| content.update(cx, |dialog, cx| dialog.submit(cx)))
        });
        field.update(cx, |field, cx| field.focus(window, cx));
    }

    pub fn confirm_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gallery = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let gallery = gallery.clone();
            alert
                .title("Undo the last date change?")
                .description("The photos from that change get their old dates back.")
                .ok_text("Undo")
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let _ = gallery.update(cx, |this, _| this.send(json!({ "cmd": "undo" })));
                    true
                })
        });
    }
}

pub struct DateDialog {
    gallery: WeakEntity<Gallery>,
    uids: Vec<SharedString>,
    summary: SharedString,
    date: Entity<InputState>,
    /// Keep the time between photos, instead of moving all to one day.
    together: bool,
    error: Option<SharedString>,
    waiting: bool,
    _typing: Subscription,
}

impl DateDialog {
    fn new(
        gallery: WeakEntity<Gallery>,
        uids: Vec<SharedString>,
        now: String,
        summary: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let one = uids.len() == 1;
        let date = cx.new(|cx| {
            let field = InputState::new(window, cx).placeholder("2007-06-01 or 2007-06-01 14:30");
            if one { field.default_value(now) } else { field }
        });
        let typing = cx.subscribe(&date, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.error = None;
                cx.notify();
            }
        });
        Self {
            gallery,
            uids,
            summary: summary.into(),
            date,
            together: one,
            error: None,
            waiting: false,
            _typing: typing,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let request = json!({
            "cmd": "setDates",
            "uids": self.uids,
            "date": self.date.read(cx).value(),
            "mode": if self.together { "shift" } else { "day" },
        });
        self.error = None;
        self.waiting = true;
        let _ = self.gallery.update(cx, |gallery, _| gallery.send(request));
        cx.notify();
    }

    /// Shows why the date was not accepted. Returns false when the dialog did not ask for anything.
    pub fn refuse(&mut self, error: SharedString, cx: &mut Context<Self>) -> bool {
        let waiting = std::mem::take(&mut self.waiting);
        if waiting {
            self.error = Some(error);
            cx.notify();
        }
        waiting
    }
}

impl Render for DateDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let choice = |id: &'static str, title: &'static str, text: &'static str| {
            Radio::new(id).label(title).child(div().text_sm().text_color(muted).child(text))
        };
        v_flex()
            .gap_4()
            .child(div().text_sm().text_color(muted).child(self.summary.clone()))
            .child(Input::new(&self.date))
            .when(self.uids.len() > 1, |form| {
                form.child(
                    RadioGroup::vertical("mode")
                        .selected_index(Some(self.together as usize))
                        .child(choice("day", "Put all on this day", "Each photo keeps its own time."))
                        .child(choice(
                            "together",
                            "Move them together",
                            "The earliest photo gets this date, and the others keep their distance from it. Good for a camera with the wrong clock.",
                        ))
                        .on_change(cx.listener(|this, index: &usize, _, cx| {
                            this.together = *index == 1;
                            this.error = None;
                            cx.notify();
                        })),
                )
            })
            .children(self.error.clone().map(|error| div().text_sm().text_color(cx.theme().danger).child(error)))
            .child(buttons(
                Button::new("change")
                    .primary()
                    .label("Change date")
                    .loading(self.waiting)
                    .disabled(self.waiting)
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            ))
    }
}

struct AlbumDialog {
    gallery: WeakEntity<Gallery>,
    count: usize,
    name: Entity<InputState>,
    _typing: Subscription,
}

impl AlbumDialog {
    fn new(gallery: WeakEntity<Gallery>, count: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Album name"));
        let typing = cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self { gallery, count, name, _typing: typing }
    }

    /// Returns false when there is no name yet.
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return false;
        }
        let request = json!({ "cmd": "createAlbum", "name": name });
        let _ = self.gallery.update(cx, |gallery, cx| gallery.change_album(request, cx));
        true
    }
}

impl Render for AlbumDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let photos = if self.count == 1 { "1 photo goes".into() } else { format!("{} photos go", number(self.count)) };
        v_flex()
            .gap_4()
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(format!("{photos} into it. They also stay in your library.")))
            .child(Input::new(&self.name))
            .child(buttons(
                Button::new("create")
                    .primary()
                    .label("Create album")
                    .disabled(self.name.read(cx).value().trim().is_empty())
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.submit(cx) {
                            window.close_dialog(cx);
                        }
                    })),
            ))
    }
}

fn buttons(confirm: Button) -> impl IntoElement {
    h_flex()
        .justify_end()
        .gap_2()
        .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
        .child(confirm)
}
