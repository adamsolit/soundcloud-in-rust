use crate::ui::Callback;
use crate::ui::context_menu::QueuePlace;
use crate::ui::icons::{self, Icon};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::models::track::Track;
use crate::models::user::UserProfile;
use crate::ui::status;
use crate::ui::track_row::{self, TrackRowHandlers, TrackRowOptions};
use crate::ui::views::stream::format_count;

pub struct ArtistProfileView {
    container: gtk::Box,
    scrolled: gtk::ScrolledWindow,
    avatar_img: gtk::Image,
    name_lbl: gtk::Label,
    handle_lbl: gtk::Label,
    location_lbl: gtk::Label,
    stats_lbl: gtk::Label,
    bio_box: gtk::Box,
    bio_lbl: gtk::Label,
    btn_follow: gtk::Button,
    btn_play_all: gtk::Button,
    spinner: gtk::Spinner,
    tracks_flow: gtk::Box,
    current_artist: Rc<RefCell<Option<UserProfile>>>,
    current_tracks: Rc<RefCell<Vec<Track>>>,
    is_following: Rc<Cell<bool>>,
    on_play_track: Callback<dyn Fn(Track)>,
    on_play_queue: Callback<dyn Fn(Vec<Track>, usize)>,
    on_like_track: Callback<dyn Fn(Track, bool)>,
    on_play_all: Callback<dyn Fn(Vec<Track>)>,
    on_select_track: Callback<dyn Fn(Track)>,
    on_toggle_follow: Callback<dyn Fn(u64, bool)>,
    on_queue_track: Callback<dyn Fn(Track, QueuePlace)>,
    on_add_to_playlist: Callback<dyn Fn(Track)>,
    on_stash_track: Callback<dyn Fn(Track)>,
    is_stashed_fn: Callback<dyn Fn(u64) -> bool>,
    more: Rc<RefCell<MoreTracks>>,
    on_load_more: Callback<dyn Fn(u64, Option<String>)>,
}

/// The rest of an artist's tracks, after the popular ones shown first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum MoreTracks {
    #[default]
    None,
    Loading,
    /// The first page, or the one at this address.
    From(Option<String>),
}

impl Default for ArtistProfileView {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtistProfileView {
    pub fn new() -> Self {
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .build();
        crate::ui::smooth_scroll::attach(&scrolled);

        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_top(16)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .hexpand(true)
            .build();

        // 1. Navigation Header Row (Back button + Spinner)

        let spinner = gtk::Spinner::builder()
            .spinning(false)
            .valign(gtk::Align::Center)
            .build();

        // 2. Artist Hero Card
        let hero_card = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(20)
            .css_classes(["account-card"])
            .hexpand(true)
            .build();

        let avatar_img = gtk::Image::builder()
            .pixel_size(96)
            .paintable(&icons::paintable(Icon::Person, false))
            .css_classes(["artist-avatar", "track-card-artwork", "artwork-placeholder"])
            .valign(gtk::Align::Center)
            .build();

        let hero_info = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();

        let name_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();

        let name_lbl = gtk::Label::builder()
            .label("Artist Name")
            .css_classes(["hero-title"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        name_row.append(&name_lbl);
        name_row.append(&spinner);

        let handle_lbl = gtk::Label::builder()
            .label("@artist")
            .css_classes(["track-card-artist"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let location_lbl = gtk::Label::builder()
            .label("")
            .css_classes(["time-label"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let stats_lbl = gtk::Label::builder()
            .label("0 followers • 0 tracks")
            .css_classes(["track-card-artist"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        // Actions: Play All and Follow
        let actions_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .margin_top(4)
            .halign(gtk::Align::Start)
            .build();

        let btn_play_all =
            crate::ui::icon_label_button(Icon::Play, true, "Play All", &["btn-pill-play"]);

        let btn_follow = crate::ui::icon_label_button(Icon::Add, false, "Follow", &["filter-chip"]);

        actions_row.append(&btn_play_all);
        actions_row.append(&btn_follow);

        hero_info.append(&name_row);
        hero_info.append(&handle_lbl);
        hero_info.append(&location_lbl);
        hero_info.append(&stats_lbl);
        hero_info.append(&actions_row);

        hero_card.append(&avatar_img);
        hero_card.append(&hero_info);
        container.append(&hero_card);

        // 3. Bio / Description Card (collapsible / conditionally visible)
        let bio_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .css_classes(["login-guide-box"])
            .visible(false)
            .build();

        let bio_title = gtk::Label::builder()
            .label("About")
            .css_classes(["track-card-title"])
            .halign(gtk::Align::Start)
            .build();

        let bio_lbl = gtk::Label::builder()
            .label("")
            .css_classes(["track-card-artist"])
            .halign(gtk::Align::Start)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .build();

        bio_box.append(&bio_title);
        bio_box.append(&bio_lbl);
        container.append(&bio_box);

        // 4. Tracks Section
        let section_header = gtk::Label::builder()
            .label("Tracks")
            .css_classes(["brand-label"])
            .halign(gtk::Align::Start)
            .margin_top(8)
            .build();
        container.append(&section_header);

        let tracks_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();
        container.append(&tracks_flow);

        scrolled.set_child(Some(&container));

        let current_artist: Rc<RefCell<Option<UserProfile>>> = Rc::new(RefCell::new(None));
        let current_tracks = Rc::new(RefCell::new(Vec::new()));
        let is_following = Rc::new(Cell::new(false));

        let on_play_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_play_queue: Callback<dyn Fn(Vec<Track>, usize)> = Rc::new(RefCell::new(None));
        let on_like_track: Callback<dyn Fn(Track, bool)> = Rc::new(RefCell::new(None));
        let on_play_all: Callback<dyn Fn(Vec<Track>)> = Rc::new(RefCell::new(None));
        let on_select_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_toggle_follow: Callback<dyn Fn(u64, bool)> = Rc::new(RefCell::new(None));
        let on_queue_track: Callback<dyn Fn(Track, QueuePlace)> = Rc::new(RefCell::new(None));
        let on_add_to_playlist: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_stash_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let is_stashed_fn: Callback<dyn Fn(u64) -> bool> = Rc::new(RefCell::new(None));

        // Connect Play All button
        let tracks_holder = Rc::clone(&current_tracks);
        let play_all_cb = Rc::clone(&on_play_all);
        btn_play_all.connect_clicked(move |_| {
            let trs = tracks_holder.borrow().clone();
            if !trs.is_empty()
                && let Some(ref cb) = *play_all_cb.borrow()
            {
                cb(trs);
            }
        });

        // Connect Follow toggle button
        let artist_holder = Rc::clone(&current_artist);
        let following_state = Rc::clone(&is_following);
        let follow_cb = Rc::clone(&on_toggle_follow);
        let btn_follow_c = btn_follow.clone();

        btn_follow.connect_clicked(move |_| {
            if let Some(ref artist) = *artist_holder.borrow() {
                let current = following_state.get();
                let new_state = !current;
                following_state.set(new_state);

                if new_state {
                    crate::ui::set_icon_label(&btn_follow_c, Icon::Check, false, "Following");
                    btn_follow_c.add_css_class("active");
                } else {
                    crate::ui::set_icon_label(&btn_follow_c, Icon::Add, false, "Follow");
                    btn_follow_c.remove_css_class("active");
                }

                if let Some(ref cb) = *follow_cb.borrow() {
                    cb(artist.id, new_state);
                }
            }
        });

        let more: Rc<RefCell<MoreTracks>> = Rc::default();
        let on_load_more: Callback<dyn Fn(u64, Option<String>)> = Rc::new(RefCell::new(None));
        {
            let (more, artist) = (Rc::clone(&more), Rc::clone(&current_artist));
            let load = Rc::clone(&on_load_more);
            crate::ui::load_more::attach(&scrolled, move || {
                let Some(id) = artist.borrow().as_ref().map(|a| a.id) else {
                    return;
                };
                let MoreTracks::From(page) = more.borrow().clone() else {
                    return;
                };
                *more.borrow_mut() = MoreTracks::Loading;
                if let Some(ref cb) = *load.borrow() {
                    cb(id, page);
                }
            });
        }

        Self {
            container,
            scrolled,
            avatar_img,
            name_lbl,
            handle_lbl,
            location_lbl,
            stats_lbl,
            bio_box,
            bio_lbl,
            btn_follow,
            btn_play_all,
            spinner,
            tracks_flow,
            current_artist,
            current_tracks,
            is_following,
            on_play_track,
            on_play_queue,
            on_like_track,
            on_play_all,
            on_select_track,
            on_toggle_follow,
            on_queue_track,
            on_add_to_playlist,
            on_stash_track,
            is_stashed_fn,
            more,
            on_load_more,
        }
    }

    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.scrolled
    }

    pub fn set_loading(&self, loading: bool) {
        self.spinner.set_spinning(loading);
    }

    pub fn set_artist(&self, user: &UserProfile) {
        *self.current_artist.borrow_mut() = Some(user.clone());

        self.name_lbl.set_label(&user.username);
        self.handle_lbl.set_label(&format!(
            "@{}",
            user.permalink.as_deref().unwrap_or(&user.username)
        ));

        let location = user.display_location().unwrap_or_default();
        if !location.is_empty() {
            self.location_lbl.set_label(&location);
            self.location_lbl.set_visible(true);
        } else {
            self.location_lbl.set_visible(false);
        }

        let followers = format_count(user.followers_count.unwrap_or(0));
        let tracks_count = user.track_count.unwrap_or(0);
        let followings = format_count(user.followings_count.unwrap_or(0));
        self.stats_lbl.set_label(&format!(
            "{} followers • {} following • {} tracks",
            followers, followings, tracks_count
        ));

        // Load avatar
        crate::ui::image_loader::load_into_image(
            &self.avatar_img,
            user.avatar_url.as_deref(),
            Icon::Person,
        );

        // Bio
        if let Some(ref bio) = user.description {
            let trimmed = bio.trim();
            if !trimmed.is_empty() {
                self.bio_lbl.set_label(trimmed);
                self.bio_box.set_visible(true);
            } else {
                self.bio_box.set_visible(false);
            }
        } else {
            self.bio_box.set_visible(false);
        }
    }

    pub fn current_artist_id(&self) -> Option<u64> {
        self.current_artist.borrow().as_ref().map(|a| a.id)
    }

    pub fn set_following(&self, following: bool) {
        self.is_following.set(following);
        if following {
            crate::ui::set_icon_label(&self.btn_follow, Icon::Check, false, "Following");
            self.btn_follow.add_css_class("active");
        } else {
            crate::ui::set_icon_label(&self.btn_follow, Icon::Add, false, "Follow");
            self.btn_follow.remove_css_class("active");
        }
    }

    pub fn set_tracks(&self, tracks: Vec<Track>) {
        self.current_tracks.borrow_mut().clear();
        status::clear(&self.tracks_flow);

        if tracks.is_empty() {
            self.tracks_flow
                .append(&status::message(Icon::Note, "No public tracks", ""));
            return;
        }

        // Set first: a short list asks for more as soon as it is laid out
        *self.more.borrow_mut() = MoreTracks::From(None);
        self.append_rows(tracks);
    }

    /// Adds a further page of tracks. Returns how many were new.
    pub fn append_tracks(&self, tracks: Vec<Track>, next: Option<String>) -> usize {
        let fresh: Vec<Track> = {
            let shown = self.current_tracks.borrow();
            tracks
                .into_iter()
                .filter(|t| !shown.iter().any(|s| s.id == t.id))
                .collect()
        };
        let added = fresh.len();
        *self.more.borrow_mut() = match next {
            Some(next) => MoreTracks::From(Some(next)),
            None => MoreTracks::None,
        };
        self.append_rows(fresh);
        added
    }

    fn append_rows(&self, tracks: Vec<Track>) {
        let first = self.current_tracks.borrow().len();
        self.current_tracks.borrow_mut().extend(tracks.clone());
        let handlers = self.row_handlers();
        for (index, track) in (first..).zip(&tracks) {
            let options = TrackRowOptions {
                liked: track.user_favorite.unwrap_or(false),
                title_opens_details: true,
                detail: track
                    .playback_count
                    .map(|plays| format!("{} plays", format_count(plays))),
                ..Default::default()
            };
            self.tracks_flow.append(&track_row::build(
                &self.current_tracks,
                index,
                track,
                &handlers,
                options,
            ));
        }
    }

    /// Clears the previous artist so their data never shows while another profile loads.
    pub fn begin_loading(&self) {
        *self.current_artist.borrow_mut() = None;
        *self.more.borrow_mut() = MoreTracks::None;
        self.current_tracks.borrow_mut().clear();
        self.name_lbl.set_label("Loading…");
        self.handle_lbl.set_label("");
        self.location_lbl.set_visible(false);
        self.stats_lbl.set_label("");
        self.bio_box.set_visible(false);
        self.set_following(false);
        crate::ui::image_loader::load_into_image(&self.avatar_img, None, Icon::Person);
        status::clear(&self.tracks_flow);
        self.tracks_flow.append(&status::skeleton_rows(6));
        self.set_loading(true);
    }

    pub fn set_error(&self, on_retry: impl Fn() + 'static) {
        self.name_lbl.set_label("Artist unavailable");
        status::clear(&self.tracks_flow);
        self.tracks_flow.append(&status::error(
            "Couldn't load this artist",
            "Check your connection and try again.",
            on_retry,
        ));
    }

    fn row_handlers(&self) -> TrackRowHandlers {
        TrackRowHandlers {
            play_queue: Rc::clone(&self.on_play_queue),
            like: Rc::clone(&self.on_like_track),
            add_to_playlist: Rc::clone(&self.on_add_to_playlist),
            queue: Rc::clone(&self.on_queue_track),
            select: Rc::clone(&self.on_select_track),
            artist: None,
            stash: Rc::clone(&self.on_stash_track),
            is_stashed: Rc::clone(&self.is_stashed_fn),
        }
    }

    pub fn connect_load_more<F: Fn(u64, Option<String>) + 'static>(&self, f: F) {
        *self.on_load_more.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_play_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_play_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_play_queue<F: Fn(Vec<Track>, usize) + 'static>(&self, f: F) {
        *self.on_play_queue.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_like_track<F: Fn(Track, bool) + 'static>(&self, f: F) {
        *self.on_like_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_play_all<F: Fn(Vec<Track>) + 'static>(&self, f: F) {
        *self.on_play_all.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_select_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_select_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_toggle_follow<F: Fn(u64, bool) + 'static>(&self, f: F) {
        *self.on_toggle_follow.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_queue_track<F: Fn(Track, QueuePlace) + 'static>(&self, f: F) {
        *self.on_queue_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_stash_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_stash_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_stash_checker<F: Fn(u64) -> bool + 'static>(&self, f: F) {
        *self.is_stashed_fn.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_add_to_playlist<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_add_to_playlist.borrow_mut() = Some(Box::new(f));
    }
}
