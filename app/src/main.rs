#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dialogs;
mod grid;
mod helper;
mod images;
mod layout;
mod moving;
mod sidebar;
mod viewer;

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::Path,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use dialogs::DateDialog;
use futures::StreamExt;
use gpui_kit::{
    assets::{Assets, IconName, icon_assets},
    component::{
        ActiveTheme, Icon, Sizable, Theme, VirtualListScrollHandle, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogId,
        input::{InputEvent, InputState},
        notification::Notification,
        spinner::Spinner,
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use helper::{Album, Event, Helper, Photo};
use images::RecentImages;
use layout::Layout;
use moving::Drag;
use serde_json::{Value, json};

/// macOS asks again after each new build of the helper, and nothing happens until then.
const OPENING: &str = if cfg!(target_os = "macos") {
    "Opening your library. If macOS asks about your keychain, choose Always Allow."
} else {
    "Opening your library..."
};
/// Height of the bar above the photos. On a Mac the window buttons sit in the same strip.
const HEADER: Pixels = px(56.);
const SIDEBAR: Pixels = px(264.);
/// Tile sizes to zoom through. Tiles stretch a little to fill the width.
const ZOOM: [f32; 5] = [90., 125., 165., 230., 330.];

icon_assets!(ExtraIcons, [CalendarClock, CalendarX2, FolderMinus, FolderPlus, Image, Images, X, ZoomIn, ZoomOut]);

/// The icons that come with the components, and ours.
struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ExtraIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut icons = Assets.list(path)?;
        icons.extend(ExtraIcons.list(path)?);
        Ok(icons)
    }
}

/// An icon-only button. The tooltip doubles as its name for screen readers.
fn icon_button(id: &'static str, icon: IconName, name: &'static str) -> Button {
    Button::new(id).ghost().icon(Icon::new(icon)).tooltip(name).accessibility_label(name)
}

/// Lets the window be moved by this area, where a Mac window has no title bar of its own.
fn drag_area(area: Div) -> Div {
    if !cfg!(target_os = "macos") {
        return area;
    }
    area.on_mouse_down(MouseButton::Left, |event, window, _| {
        if event.click_count == 2 {
            window.titlebar_double_click();
        } else {
            window.start_window_move();
        }
    })
}

/// Our accent color, in light and in dark mode.
fn set_accent(cx: &mut App) {
    Theme::update(cx, |theme| {
        for config in [&mut theme.light_theme, &mut theme.dark_theme] {
            let config = Rc::make_mut(config);
            config.radius = Some(8);
            config.colors.primary = Some("#0071e3".into());
            config.colors.primary_hover = Some("#0077ed".into());
            config.colors.primary_active = Some("#0062c4".into());
            config.colors.primary_foreground = Some("#ffffff".into());
            config.colors.ring = Some("#0071e3".into());
        }
    });
}

/// `19267` as `19,267`.
fn number(count: usize) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

enum Screen {
    Starting,
    SignedOut,
    Library,
}

#[derive(Clone, PartialEq)]
enum Section {
    All,
    /// Photos that are only dated by their upload.
    Undated,
    Album(SharedString),
}

struct Gallery {
    helper: Option<Helper>,
    screen: Screen,
    status: SharedString,

    photos: Vec<Photo>,
    /// Photos of the open section that match the search, as positions in `photos`.
    shown: Vec<usize>,
    section: Section,
    albums: Vec<Album>,
    albums_loaded: bool,
    /// Photos of the albums opened so far.
    album_photos: HashMap<SharedString, HashSet<SharedString>>,

    layout: Layout,
    width: Pixels,
    zoom: usize,
    /// The photo to keep at the top while the window or the zoom changes, until the next scroll.
    kept_top: Option<usize>,
    scroll: VirtualListScrollHandle,
    /// Where the pointer is on the timeline at the right edge.
    timeline_hover: Option<Pixels>,
    scrubbing: bool,
    /// Photos on their way to another time.
    drag: Option<Drag>,

    /// Always among the shown photos, so a change never touches one that is out of sight.
    selected: HashSet<SharedString>,
    anchor: Option<usize>,
    viewing: Option<SharedString>,

    /// `None` when Proton has no thumbnail for the photo.
    thumbs: HashMap<SharedString, Option<Arc<Path>>>,
    asked_thumbs: Vec<SharedString>,
    previews: HashMap<SharedString, Option<Arc<Path>>>,
    images: Entity<RecentImages>,

    search: Entity<InputState>,
    date_dialog: Option<(DialogId, Entity<DateDialog>)>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        set_accent(cx);
        Theme::sync_system_appearance(Some(window), cx);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search file names"));
        let subscriptions = [
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.filter(cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| Theme::sync_system_appearance(Some(window), cx)),
            cx.on_app_quit(|this, _| {
                if let Some(helper) = &this.helper {
                    helper.stop();
                }
                async {}
            }),
        ];

        let (helper, status) = match Helper::start() {
            Ok((helper, mut events)) => {
                cx.spawn_in(window, async move |this, cx| {
                    while let Some(event) = events.next().await {
                        if this.update_in(cx, |this, window, cx| this.handle(event, window, cx)).is_err() {
                            return;
                        }
                    }
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.helper = None;
                        this.status = "Not connected. Restart the app.".into();
                        this.show_error("The connection to Proton stopped. Restart the app.", window, cx);
                    });
                })
                .detach();
                (Some(helper), OPENING.into())
            }
            Err(error) => (None, format!("Could not start gallery-helper: {error}").into()),
        };

        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            helper,
            screen: Screen::Starting,
            status,
            photos: Vec::new(),
            shown: Vec::new(),
            section: Section::All,
            albums: Vec::new(),
            albums_loaded: false,
            album_photos: HashMap::new(),
            layout: Layout::default(),
            width: px(0.),
            zoom: 2,
            kept_top: None,
            scroll: VirtualListScrollHandle::new(),
            timeline_hover: None,
            scrubbing: false,
            drag: None,
            selected: HashSet::new(),
            anchor: None,
            viewing: None,
            thumbs: HashMap::new(),
            asked_thumbs: Vec::new(),
            previews: HashMap::new(),
            images: cx.new(|_| RecentImages::default()),
            search,
            date_dialog: None,
            focus,
            _subscriptions: subscriptions,
        }
    }

    fn send(&mut self, request: Value) {
        if let Some(helper) = &mut self.helper
            && let Err(error) = helper.send(request)
        {
            self.status = format!("Could not reach the helper: {error}").into();
        }
    }

    fn handle(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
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
                self.filter(cx);
            }
            Event::Albums { albums } => {
                self.albums = albums;
                self.albums_loaded = true;
            }
            Event::Album { uid, photos } => {
                self.album_photos.insert(uid, photos);
                self.filter(cx);
            }
            Event::Thumb { uid, path } => {
                self.thumbs.insert(uid, path);
            }
            Event::Preview { uid, path } => {
                self.previews.insert(uid, path);
            }
            Event::DatesAccepted => {
                if let Some((id, _)) = self.date_dialog.take() {
                    window.close_dialog_by_id(id, cx);
                }
            }
            Event::Status { text } => self.status = text,
            Event::Done { text, undo } => self.show_done(text, undo, window, cx),
            Event::Error { text } => {
                self.status = "".into();
                let waiting = self.date_dialog.as_ref().is_some_and(|(_, dialog)| {
                    dialog.update(cx, |dialog, cx| dialog.refuse(text.clone(), cx))
                });
                if !waiting {
                    self.show_error(text, window, cx);
                }
            }
        }
        cx.notify();
    }

    fn show_done(&self, text: SharedString, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        struct Done;
        let gallery = cx.weak_entity();
        let mut note = Notification::success(text).id::<Done>();
        if undo {
            note = note
                .action(move |_, _, cx| {
                    let gallery = gallery.clone();
                    Button::new("undo").small().label("Undo").on_click(cx.listener(move |note, _, window, cx| {
                        let _ = gallery.update(cx, |this, _| this.send(json!({ "cmd": "undo" })));
                        note.dismiss(window, cx);
                    }))
                })
                .timeout(Some(Duration::from_secs(10)));
        }
        window.push_notification(note, cx);
    }

    fn show_error(&self, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        window.push_notification(Notification::error(text), cx);
        cx.notify();
    }

    /// Picks the photos to show from the open section and the search.
    fn filter(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_lowercase();
        let album = match &self.section {
            Section::Album(uid) => Some(self.album_photos.get(uid)),
            _ => None,
        };
        self.shown = (0..self.photos.len())
            .filter(|&i| {
                let photo = &self.photos[i];
                (photo.undated || self.section != Section::Undated)
                    && album.is_none_or(|photos| photos.is_some_and(|photos| photos.contains(&photo.uid)))
                    && photo.name.to_lowercase().contains(&query)
            })
            .collect();

        let shown: HashSet<_> = self.shown.iter().map(|&i| &self.photos[i].uid).collect();
        self.selected.retain(|uid| shown.contains(uid));
        self.viewing.take_if(|uid| !shown.contains(uid));
        self.anchor = None;
        self.kept_top = None;
        self.lay_out();
        cx.notify();
    }

    fn lay_out(&mut self) {
        let days = self.shown.iter().map(|&i| self.photos[i].day.as_ref());
        self.layout = Layout::new(days, self.width, px(ZOOM[self.zoom]));
    }

    /// Lays out again for another width or zoom, and keeps the same photos on screen.
    fn resize(&mut self, width: Pixels, zoom: usize) {
        if width == self.width && zoom == self.zoom {
            return;
        }
        let top = self.kept_top.or_else(|| self.layout.first_below(-self.scroll.base_handle().offset().y));
        self.kept_top = top;
        self.width = width;
        self.zoom = zoom;
        self.lay_out();
        if let Some(top) = top {
            self.scroll.scroll_to_item(self.layout.row_of(top), ScrollStrategy::Top);
        }
    }

    fn zoom_by(&mut self, step: isize, cx: &mut Context<Self>) {
        let zoom = self.zoom.saturating_add_signed(step).min(ZOOM.len() - 1);
        self.resize(self.width, zoom);
        cx.notify();
    }

    fn open(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Section::Album(uid) = &section {
            let request = json!({ "cmd": "album", "uid": uid });
            self.send(request);
        }
        self.section = section;
        self.viewing = None;
        self.selected.clear();
        self.scroll.base_handle().set_offset(Point::default());
        self.filter(cx);
    }

    fn uid(&self, position: usize) -> SharedString {
        self.photos[self.shown[position]].uid.clone()
    }

    /// Selects a photo or takes it out again. With `extend`, selects everything since the last one.
    fn pick(&mut self, position: usize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some(anchor) = self.anchor.filter(|_| extend) {
            for position in anchor.min(position)..=anchor.max(position) {
                self.selected.insert(self.uid(position));
            }
        } else {
            let uid = self.uid(position);
            if !self.selected.remove(&uid) {
                self.selected.insert(uid);
            }
        }
        self.anchor = Some(position);
        cx.notify();
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = (0..self.shown.len()).map(|position| self.uid(position)).collect();
        cx.notify();
    }

    /// The photos that "Adjust date" and "Add to album" are about.
    fn targets(&self) -> Vec<SharedString> {
        match &self.viewing {
            Some(uid) => vec![uid.clone()],
            None => self.selected.iter().cloned().collect(),
        }
    }

    fn change_album(&mut self, mut request: Value, cx: &mut Context<Self>) {
        request["uids"] = json!(self.targets());
        self.status = "Changing album...".into();
        self.send(request);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Leave typing in fields and dialogs alone.
        if !self.focus.is_focused(window) || !matches!(self.screen, Screen::Library) {
            return;
        }
        let command = event.keystroke.modifiers.secondary(cx);
        match event.keystroke.key.as_str() {
            "escape" if self.cancel_drag(window, cx) => {}
            "escape" if self.viewing.is_some() => self.close_viewer(window, cx),
            "escape" => self.selected.clear(),
            "left" => self.step(false, cx),
            "right" => self.step(true, cx),
            "a" if command && self.viewing.is_none() => self.select_all(cx),
            "=" | "+" if command => self.zoom_by(1, cx),
            "-" if command => self.zoom_by(-1, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Asks for thumbnails that are not here yet. Album covers come along.
    fn load_thumbs(&mut self, uids: impl Iterator<Item = SharedString>) {
        let covers = self.albums.iter().filter_map(|album| album.cover.clone());
        let missing: Vec<_> = uids.chain(covers).filter(|uid| !self.thumbs.contains_key(uid)).collect();
        // Asked photos drop out of the list as they arrive, only new ones need another request.
        if missing.iter().any(|uid| !self.asked_thumbs.contains(uid)) {
            self.send(json!({ "cmd": "thumbs", "uids": missing }));
            self.asked_thumbs = missing;
        }
    }

    fn thumb(&self, uid: &SharedString) -> Option<Img> {
        let path = self.thumbs.get(uid)?.clone()?;
        Some(img(path).image_cache(&self.images).size_full().object_fit(ObjectFit::Cover))
    }

    fn render_welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(Icon::new(IconName::Images).size(px(56.)).text_color(cx.theme().primary))
            .child(div().text_2xl().font_weight(FontWeight::SEMIBOLD).child("Proton gallery"))
            .when(matches!(self.screen, Screen::SignedOut), |page| {
                page.child(div().text_color(muted).child("Browse your Proton Drive photos, fix their dates and sort them into albums."))
                    .child(
                        Button::new("sign-in").primary().large().mt_4().label("Sign in with your browser").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.status = "Opening Proton's sign-in page...".into();
                                this.send(json!({ "cmd": "login" }));
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        div().text_xs().text_color(muted)
                            .child("This is a third-party application not officially supported by Proton."),
                    )
            })
            .when(!self.status.is_empty(), |page| {
                page.child(
                    div().flex().items_center().gap_2().mt_4().text_sm().text_color(muted)
                        .when(self.helper.is_some(), |line| line.child(Spinner::new().small()))
                        .child(self.status.clone()),
                )
            })
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div()
            .size_full()
            .flex()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        if !matches!(self.screen, Screen::Library) {
            return page.child(self.render_welcome(cx));
        }
        if let Some(uid) = self.viewing.clone() {
            return page.child(self.render_viewer(&uid, window, cx));
        }

        self.resize(window.viewport_size().width - SIDEBAR - grid::MARGIN - grid::TIMELINE, self.zoom);
        self.follow_drag(window, cx);
        page.child(self.render_sidebar(cx)).child(self.render_main(window, cx))
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(Icons)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx| {
            gpui_kit::init(cx);
            let mac = cfg!(target_os = "macos");
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1280.), px(860.)), cx)),
                window_min_size: Some(size(px(820.), px(560.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Proton gallery".into()),
                    appears_transparent: mac,
                    traffic_light_position: mac.then(|| point(px(20.), px(21.))),
                }),
                app_owns_titlebar_drag: mac,
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Gallery::new(window, cx)))
                .detach_and_log_err(cx);
            cx.activate(true);
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn writes_numbers_with_separators() {
        assert_eq!([0, 999, 1000, 19267, 1234567].map(super::number), ["0", "999", "1,000", "19,267", "1,234,567"]);
    }
}
