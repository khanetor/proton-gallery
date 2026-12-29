#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod helper;
mod images;

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::Path,
    rc::Rc,
    sync::Arc,
};

use futures::StreamExt;
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, Selectable, Sizable, VirtualListScrollHandle,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
        scroll::ScrollableElement,
        v_flex, v_virtual_list,
    },
    prelude::FluentBuilder,
    *,
};
use helper::{Album, Event, Helper, Photo};
use images::RecentImages;
use serde_json::json;

const SIDEBAR: Pixels = px(250.);
const TILE: Pixels = px(160.);
const GAP: Pixels = px(4.);
const MONTH_HEIGHT: Pixels = px(48.);
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

#[derive(Debug, PartialEq)]
enum Row {
    Month { label: String, count: usize },
    /// Positions in `Gallery::shown`.
    Photos(Range<usize>),
}

/// Splits photos, newest first, into months and rows of `columns` photos.
fn arrange<'a>(days: impl Iterator<Item = &'a str>, columns: usize) -> Vec<Row> {
    let months: Vec<&str> = days.map(|day| &day[..7]).collect();
    let mut rows = Vec::new();
    let mut start = 0;
    for month in months.chunk_by(|a, b| a == b) {
        let (year, number) = month[0].split_at(4);
        let name = number[1..].parse().ok().and_then(|n: usize| MONTHS.get(n - 1));
        rows.push(Row::Month {
            label: format!("{} {year}", name.unwrap_or(&"")),
            count: month.len(),
        });
        let end = start + month.len();
        rows.extend((start..end).step_by(columns).map(|i| Row::Photos(i..end.min(i + columns))));
        start = end;
    }
    rows
}

enum Screen {
    Starting,
    SignedOut,
    Library,
}

struct Gallery {
    helper: Option<Helper>,
    screen: Screen,
    status: SharedString,
    error: Option<SharedString>,

    photos: Vec<Photo>,
    /// Photos that pass the filters, as positions in `photos`.
    shown: Vec<usize>,
    rows: Vec<Row>,
    row_sizes: Rc<Vec<Size<Pixels>>>,
    /// Year, number of photos and its first row.
    years: Vec<(SharedString, usize, usize)>,
    columns: usize,
    only_undated: bool,

    albums: Vec<Album>,
    /// Photos of the albums opened so far.
    album_photos: HashMap<SharedString, HashSet<SharedString>>,
    open_album: Option<SharedString>,

    /// Always among the shown photos, so a date change never touches one that is out of sight.
    selected: HashSet<SharedString>,
    anchor: Option<usize>,
    viewing: Option<SharedString>,

    /// `None` when Proton has no thumbnail for the photo.
    thumbs: HashMap<SharedString, Option<Arc<Path>>>,
    asked_thumbs: Vec<SharedString>,
    previews: HashMap<SharedString, Option<Arc<Path>>>,
    images: Entity<RecentImages>,

    search: Entity<InputState>,
    date: Entity<InputState>,
    album_name: Entity<InputState>,
    scroll: VirtualListScrollHandle,
    focus: FocusHandle,
    _search_changed: Subscription,
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search names"));
        let date = cx.new(|cx| InputState::new(window, cx).placeholder("2007-06-01 or 2007-06-01 14:30"));
        let album_name = cx.new(|cx| InputState::new(window, cx).placeholder("New album name"));
        let search_changed = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.arrange(cx);
            }
        });

        let (helper, error) = match Helper::start() {
            Ok((helper, mut events)) => {
                cx.spawn(async move |this, cx| {
                    while let Some(event) = events.next().await {
                        if this.update(cx, |this, cx| this.handle(event, cx)).is_err() {
                            return;
                        }
                    }
                    let _ = this.update(cx, |this, cx| {
                        this.helper = None;
                        this.error = Some("The connection to Proton stopped. Restart the app.".into());
                        cx.notify();
                    });
                })
                .detach();
                (Some(helper), None)
            }
            Err(error) => (None, Some(format!("Could not start gallery-helper: {error}").into())),
        };

        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            helper,
            screen: Screen::Starting,
            status: "Starting...".into(),
            error,
            photos: Vec::new(),
            shown: Vec::new(),
            rows: Vec::new(),
            row_sizes: Rc::default(),
            years: Vec::new(),
            columns: 1,
            only_undated: false,
            albums: Vec::new(),
            album_photos: HashMap::new(),
            open_album: None,
            selected: HashSet::new(),
            anchor: None,
            viewing: None,
            thumbs: HashMap::new(),
            asked_thumbs: Vec::new(),
            previews: HashMap::new(),
            images: cx.new(|_| RecentImages::default()),
            search,
            date,
            album_name,
            scroll: VirtualListScrollHandle::new(),
            focus,
            _search_changed: search_changed,
        }
    }

    fn send(&mut self, request: serde_json::Value) {
        if let Some(helper) = &mut self.helper
            && let Err(error) = helper.send(request)
        {
            self.error = Some(format!("Could not reach the helper: {error}").into());
        }
    }

    fn handle(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::SignedOut => {
                self.screen = Screen::SignedOut;
                self.status = "".into();
            }
            Event::SignInUrl { url } => {
                cx.open_url(&url);
                self.status = "Finish signing in in your browser, then come back here.".into();
            }
            Event::Library { photos } => {
                self.screen = Screen::Library;
                self.photos = photos;
                self.arrange(cx);
            }
            Event::Albums { albums } => self.albums = albums,
            Event::Album { uid, photos } => {
                self.album_photos.insert(uid, photos);
                self.arrange(cx);
            }
            Event::Thumb { uid, path } => {
                self.thumbs.insert(uid, path);
            }
            Event::Preview { uid, path } => {
                self.previews.insert(uid, path);
            }
            Event::Status { text } => self.status = text,
            Event::Error { text } => {
                self.status = "".into();
                self.error = Some(text);
            }
        }
        cx.notify();
    }

    /// Applies the filters and lays out the rows again.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_lowercase();
        let album = self.open_album.as_ref().map(|uid| self.album_photos.get(uid));
        self.shown = (0..self.photos.len())
            .filter(|&i| {
                let photo = &self.photos[i];
                (photo.undated || !self.only_undated)
                    && album.is_none_or(|photos| photos.is_some_and(|photos| photos.contains(&photo.uid)))
                    && photo.name.to_lowercase().contains(&query)
            })
            .collect();
        self.rows = arrange(self.shown.iter().map(|&i| self.photos[i].day.as_ref()), self.columns);
        self.row_sizes = Rc::new(
            self.rows
                .iter()
                .map(|row| match row {
                    Row::Month { .. } => size(px(0.), MONTH_HEIGHT),
                    Row::Photos(_) => size(px(0.), TILE + GAP),
                })
                .collect(),
        );

        self.years.clear();
        for (index, row) in self.rows.iter().enumerate() {
            if let Row::Month { label, count } = row {
                let year = &label[label.len() - 4..];
                match self.years.last_mut() {
                    Some((last, total, _)) if last.as_ref() == year => *total += count,
                    _ => self.years.push((year.to_string().into(), *count, index)),
                }
            }
        }

        let shown: HashSet<_> = self.shown.iter().map(|&i| &self.photos[i].uid).collect();
        self.selected.retain(|uid| shown.contains(uid));
        self.viewing.take_if(|uid| !shown.contains(uid));
        self.anchor = None;
        cx.notify();
    }

    fn click(&mut self, position: usize, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let uid = self.photos[self.shown[position]].uid.clone();
        let modifiers = event.modifiers();
        if event.click_count() == 2 {
            self.view(position, cx);
        } else if modifiers.shift {
            let anchor = *self.anchor.get_or_insert(position);
            let range = anchor.min(position)..=anchor.max(position);
            self.selected = self.shown[range].iter().map(|&i| self.photos[i].uid.clone()).collect();
        } else {
            if !modifiers.secondary(cx) {
                self.selected.clear();
            }
            if !self.selected.remove(&uid) {
                self.selected.insert(uid);
            }
            self.anchor = Some(position);
        }
        self.error = None;
        cx.notify();
    }

    /// Opens a photo large. It becomes the selection, so its date can be changed right there.
    fn view(&mut self, position: usize, cx: &mut Context<Self>) {
        let Some(&index) = self.shown.get(position) else {
            return;
        };
        let uid = self.photos[index].uid.clone();
        if !self.previews.contains_key(&uid) {
            self.send(json!({ "cmd": "preview", "uid": uid }));
        }
        self.selected = HashSet::from([uid.clone()]);
        self.anchor = Some(position);
        self.viewing = Some(uid);
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let position = self.shown.iter().position(|&i| Some(&self.photos[i].uid) == self.viewing.as_ref());
        let next = position.and_then(|p| if forward { Some(p + 1) } else { p.checked_sub(1) });
        if let Some(next) = next {
            self.view(next, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Leave typing in the search and date fields alone.
        if !self.focus.is_focused(window) {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" if self.viewing.take().is_none() => self.selected.clear(),
            "left" => self.step(false, cx),
            "right" => self.step(true, cx),
            "a" if event.keystroke.modifiers.secondary(cx) && self.viewing.is_none() => {
                self.selected = self.shown.iter().map(|&i| self.photos[i].uid.clone()).collect();
            }
            _ => {}
        }
        cx.notify();
    }

    fn set_dates(&mut self, mode: &str, cx: &mut Context<Self>) {
        let date = self.date.read(cx).value();
        let uids: Vec<_> = self.selected.iter().collect();
        let request = json!({ "cmd": "setDates", "uids": uids, "date": date.as_ref(), "mode": mode });
        self.error = None;
        self.status = "Changing dates...".into();
        self.send(request);
        cx.notify();
    }

    /// Shows one album, or all photos.
    fn open_album(&mut self, album: Option<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some(uid) = &album {
            self.send(json!({ "cmd": "album", "uid": uid }));
        }
        self.open_album = album;
        self.viewing = None;
        self.selected.clear();
        self.error = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.arrange(cx);
    }

    /// Sends an album request about the selected photos.
    fn change_album(&mut self, mut request: serde_json::Value, cx: &mut Context<Self>) {
        request["uids"] = self.selected.iter().map(|uid| uid.as_ref()).collect();
        self.error = None;
        self.status = "Changing album...".into();
        self.send(request);
        cx.notify();
    }

    fn create_album(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.album_name.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.error = Some("Type a name for the new album first.".into());
            cx.notify();
            return;
        }
        self.album_name.update(cx, |input, cx| input.set_value("", window, cx));
        self.change_album(json!({ "cmd": "createAlbum", "name": name }), cx);
    }

    /// Asks for thumbnails of the rows on screen.
    fn load_thumbs(&mut self, rows: Range<usize>) {
        let missing: Vec<_> = self.rows[rows]
            .iter()
            .flat_map(|row| match row {
                Row::Photos(positions) => positions.clone(),
                Row::Month { .. } => 0..0,
            })
            .map(|position| self.photos[self.shown[position]].uid.clone())
            .filter(|uid| !self.thumbs.contains_key(uid))
            .collect();
        // Asked photos drop out of the list as they arrive, only new ones need another request.
        if missing.iter().any(|uid| !self.asked_thumbs.contains(uid)) {
            self.send(json!({ "cmd": "thumbs", "uids": missing }));
            self.asked_thumbs = missing;
        }
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let undated = self.photos.iter().filter(|photo| photo.undated).count();
        v_flex()
            .w(SIDEBAR)
            .h_full()
            .flex_none()
            .p_3()
            .gap_3()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().border)
            .child(Input::new(&self.search).small().cleanable(true))
            .child(
                Button::new("undated")
                    .small()
                    .label(format!("Dated by upload ({undated})"))
                    .selected(self.only_undated)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.only_undated = !this.only_undated;
                        this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        this.arrange(cx);
                    })),
            )
            .child(
                Button::new("all")
                    .small()
                    .label(format!("All photos ({})", self.photos.len()))
                    .selected(self.open_album.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.open_album(None, window, cx))),
            )
            .child(
                v_flex().id("albums").flex_1().min_h_0().overflow_y_scroll().children(self.albums.iter().map(|album| {
                    let uid = album.uid.clone();
                    Button::new(uid.clone())
                        .ghost()
                        .small()
                        .w_full()
                        .label(format!("{}  ({})", album.name, album.count))
                        .selected(self.open_album.as_ref() == Some(&uid))
                        .on_click(cx.listener(move |this, _, window, cx| this.open_album(Some(uid.clone()), window, cx)))
                })),
            )
            .child(
                v_flex().id("years").flex_1().min_h_0().overflow_y_scroll().children(
                    self.years.iter().map(|(year, count, row)| {
                        let row = *row;
                        Button::new(year.clone())
                            .ghost()
                            .small()
                            .w_full()
                            .label(format!("{year}  ({count})"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.viewing = None;
                                this.scroll.scroll_to_item(row, ScrollStrategy::Top);
                                cx.notify();
                            }))
                    }),
                ),
            )
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(self.status.clone()))
            .child(
                Button::new("undo")
                    .small()
                    .label("Undo last date change")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.error = None;
                        this.send(json!({ "cmd": "undo" }));
                        cx.notify();
                    })),
            )
    }

    fn render_tile(&self, position: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let photo = &self.photos[self.shown[position]];
        let selected = self.selected.contains(&photo.uid);
        let thumb = self.thumbs.get(&photo.uid);
        div()
            .id(("photo", position))
            .role(Role::Button)
            .aria_label(photo.name.clone())
            .relative()
            .flex_none()
            .size(TILE)
            .overflow_hidden()
            .bg(cx.theme().muted)
            .map(|tile| match thumb {
                Some(Some(path)) => tile.child(
                    img(path.clone()).image_cache(&self.images).size_full().object_fit(ObjectFit::Cover),
                ),
                Some(None) => tile.p_2().text_xs().child(photo.name.clone()),
                None => tile,
            })
            .when(photo.video, |tile| {
                tile.child(
                    div().absolute().bottom_1().left_1().px_1().rounded_sm().text_xs()
                        .bg(black().opacity(0.6)).text_color(white()).child("Video"),
                )
            })
            .when(selected, |tile| {
                tile.child(
                    div().absolute().inset_0().border_4().border_color(cx.theme().blue)
                        .bg(cx.theme().blue.opacity(0.25)),
                )
            })
            .on_click(cx.listener(move |this, event, window, cx| this.click(position, event, window, cx)))
    }

    fn render_grid(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .when(self.shown.is_empty(), |grid| {
                let loading = self.open_album.as_ref().is_some_and(|uid| !self.album_photos.contains_key(uid));
                grid.p_6().child(if loading { "Loading album..." } else { "No photos match." })
            })
            .child(
                v_virtual_list(cx.entity(), "grid", self.row_sizes.clone(), |this, range, _, cx| {
                    this.load_thumbs(range.clone());
                    range
                        .map(|index| match &this.rows[index] {
                            Row::Month { label, count } => h_flex()
                                .h(MONTH_HEIGHT)
                                .gap_2()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(label.clone()))
                                .child(div().text_sm().text_color(cx.theme().muted_foreground).child(count.to_string())),
                            Row::Photos(positions) => h_flex()
                                .h(TILE + GAP)
                                .gap(GAP)
                                .items_start()
                                .children(positions.clone().map(|position| this.render_tile(position, cx))),
                        })
                        .collect()
                })
                .track_scroll(&self.scroll)
                .px_4(),
            )
            .vertical_scrollbar(&self.scroll)
    }

    fn render_viewer(&self, uid: &SharedString, cx: &mut Context<Self>) -> impl IntoElement {
        let preview = self.previews.get(uid);
        let image = preview.or_else(|| self.thumbs.get(uid)).cloned().flatten();
        v_flex()
            .flex_1()
            .min_h_0()
            .bg(black())
            .child(
                h_flex()
                    .p_2()
                    .gap_2()
                    .bg(cx.theme().background)
                    .child(Button::new("back").small().label("Back to all photos").on_click(cx.listener(
                        |this, _, window, cx| {
                            window.focus(&this.focus, cx);
                            this.viewing = None;
                            cx.notify();
                        },
                    )))
                    .child(Button::new("previous").small().label("Previous").on_click(cx.listener(|this, _, _, cx| this.step(false, cx))))
                    .child(Button::new("next").small().label("Next").on_click(cx.listener(|this, _, _, cx| this.step(true, cx))))
                    .when(preview.is_none(), |bar| bar.child("Loading...")),
            )
            .child(div().relative().flex_1().min_h_0().map(|frame| match image {
                Some(path) => frame.child(
                    img(path).image_cache(&self.images).absolute().inset_0().size_full().object_fit(ObjectFit::Contain),
                ),
                None => frame.text_color(white()).child("Proton has no preview of this file."),
            }))
    }

    fn render_date_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut chosen = self.photos.iter().filter(|photo| self.selected.contains(&photo.uid));
        let newest = chosen.next();
        let oldest = chosen.last().or(newest);
        let summary = match (oldest, newest) {
            (Some(oldest), Some(newest)) if self.selected.len() > 1 => {
                format!("{} selected, {} to {}", self.selected.len(), oldest.day, newest.day)
            }
            (Some(photo), _) => format!("{}  {} {}", photo.name, photo.day, photo.time),
            _ => String::new(),
        };
        v_flex()
            .p_3()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(summary)
            .child(
                h_flex()
                    .gap_2()
                    .child(div().w(px(280.)).child(Input::new(&self.date).small()))
                    .child(
                        Button::new("set-day")
                            .small()
                            .primary()
                            .label("Set day")
                            .tooltip("Puts every selected photo on this day. Each keeps its own time.")
                            .disabled(self.helper.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.set_dates("day", cx))),
                    )
                    .child(
                        Button::new("shift")
                            .small()
                            .label("Shift together")
                            .tooltip("Moves the earliest selected photo to this date. The others keep their distance from it.")
                            .disabled(self.helper.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.set_dates("shift", cx))),
                    ),
            )
            .child(self.render_album_bar(cx))
    }

    fn render_album_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let gallery = cx.weak_entity();
        let albums = self.albums.clone();
        h_flex()
            .gap_2()
            .child(div().w(px(280.)).child(Input::new(&self.album_name).small()))
            .child(
                Button::new("create-album")
                    .small()
                    .label("Create album from selection")
                    .disabled(self.helper.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.create_album(window, cx))),
            )
            .child(
                Button::new("add-to-album")
                    .small()
                    .label("Add to album")
                    .disabled(self.helper.is_none() || albums.is_empty())
                    .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                        albums.iter().fold(menu.scrollable(true).max_h(px(400.)), |menu, album| {
                            let (gallery, uid) = (gallery.clone(), album.uid.clone());
                            menu.item(PopupMenuItem::new(album.name.clone()).on_click(move |_, _, cx| {
                                let request = json!({ "cmd": "addToAlbum", "uid": uid });
                                let _ = gallery.update(cx, |this, cx| this.change_album(request, cx));
                            }))
                        })
                    }),
            )
            .children(self.open_album.clone().map(|uid| {
                Button::new("remove-from-album")
                    .small()
                    .label("Remove from this album")
                    .tooltip("The photos stay in your timeline.")
                    .disabled(self.helper.is_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_album(json!({ "cmd": "removeFromAlbum", "uid": uid }), cx);
                    }))
            }))
    }

    fn render_welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let signed_out = matches!(self.screen, Screen::SignedOut);
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .when(signed_out, |page| {
                page.child("This is a third-party application not officially supported by Proton.").child(
                    Button::new("sign-in")
                        .primary()
                        .label("Sign in with your browser")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.error = None;
                            this.status = "Opening Proton's sign-in page...".into();
                            this.send(json!({ "cmd": "login" }));
                            cx.notify();
                        })),
                )
            })
            .child(self.status.clone())
            .children(self.error.clone().map(|error| div().text_color(cx.theme().danger).child(error)))
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        if !matches!(self.screen, Screen::Library) {
            return page.child(self.render_welcome(cx));
        }

        let width = window.viewport_size().width - SIDEBAR - px(40.);
        let columns = ((width / (TILE + GAP)) as usize).max(1);
        if columns != self.columns {
            self.columns = columns;
            self.arrange(cx);
        }

        page.child(
            h_flex().size_full().items_start().child(self.render_sidebar(cx)).child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .map(|main| match &self.viewing {
                        Some(uid) => main.child(self.render_viewer(uid, cx)),
                        None => main.child(self.render_grid(cx)),
                    })
                    .children(self.error.clone().map(|error| {
                        div().px_3().py_2().text_color(cx.theme().danger).child(error)
                    }))
                    .when(!self.selected.is_empty(), |main| main.child(self.render_date_bar(cx))),
            ),
        )
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx| {
            gpui_kit::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1280.), px(860.)), cx)),
                titlebar: Some(TitlebarOptions { title: Some("Proton gallery".into()), ..Default::default() }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Gallery::new(window, cx)))
                .detach_and_log_err(cx);
            cx.activate(true);
        });
}

#[cfg(test)]
mod tests {
    use super::{Row, arrange};

    #[test]
    fn arranges_photos_by_month_and_row() {
        let days = ["2024-05-03", "2024-05-02", "2024-05-01", "2007-12-31"];
        let month = |label: &str, count| Row::Month { label: label.into(), count };
        assert_eq!(
            arrange(days.into_iter(), 2),
            [month("May 2024", 3), Row::Photos(0..2), Row::Photos(2..3), month("December 2007", 1), Row::Photos(3..4)]
        );
        assert_eq!(arrange([].into_iter(), 2), []);
    }
}
