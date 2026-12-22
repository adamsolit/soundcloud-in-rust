use crate::ui::Callback;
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
    on_queue_track: Callback<dyn Fn(Track)>,
    on_add_to_playlist: Callback<dyn Fn(Track)>,
    on_stash_track: Callback<dyn Fn(Track)>,
    is_stashed_fn: Callback<dyn Fn(u64) -> bool>,
    on_back: Callback<dyn Fn()>,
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
        let nav_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();

        let btn_back = gtk::Button::builder()
            .label("Back")
            .icon_name("go-previous-symbolic")
            .css_classes(["filter-chip"])
            .halign(gtk::Align::Start)
            .build();

        let spinner = gtk::Spinner::builder()
            .spinning(false)
            .valign(gtk::Align::Center)
            .build();

        nav_row.append(&btn_back);
        nav_row.append(&spinner);
        container.append(&nav_row);

        // 2. Artist Hero Card
        let hero_card = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(20)
            .css_classes(["account-card"])
            .hexpand(true)
            .build();

        let avatar_img = gtk::Image::builder()
            .pixel_size(96)
            .icon_name("avatar-default-symbolic")
            .css_classes(["artist-avatar", "track-card-artwork"])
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
            .css_classes(["brand-label"])
            .halign(gtk::Align::Start)
            .build();

        name_row.append(&name_lbl);

        let handle_lbl = gtk::Label::builder()
            .label("@artist")
            .css_classes(["track-card-artist"])
            .halign(gtk::Align::Start)
            .build();

        let location_lbl = gtk::Label::builder()
            .label("")
            .css_classes(["time-label"])
            .halign(gtk::Align::Start)
            .build();

        let stats_lbl = gtk::Label::builder()
            .label("0 followers • 0 tracks")
            .css_classes(["track-card-artist"])
            .halign(gtk::Align::Start)
            .build();

        // Actions: Play All and Follow
        let actions_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .margin_top(4)
            .halign(gtk::Align::Start)
            .build();

        let btn_play_all = gtk::Button::builder()
            .label("Play All")
            .icon_name("media-playback-start-symbolic")
            .css_classes(["btn-pill-play"])
            .height_request(36)
            .build();

        let btn_follow = gtk::Button::builder()
            .label("Follow")
            .icon_name("list-add-symbolic")
            .css_classes(["filter-chip"])
            .height_request(36)
            .build();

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
            .label("Tracks & Recitations")
            .css_classes(["brand-label"])
            .halign(gtk::Align::Start)
            .margin_top(8)
            .build();
        container.append(&section_header);

        let tracks_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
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
        let on_queue_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_add_to_playlist: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_stash_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let is_stashed_fn: Callback<dyn Fn(u64) -> bool> = Rc::new(RefCell::new(None));
        let on_back: Callback<dyn Fn()> = Rc::new(RefCell::new(None));

        // Connect Back button
        let back_cb = Rc::clone(&on_back);
        btn_back.connect_clicked(move |_| {
            if let Some(ref cb) = *back_cb.borrow() {
                cb();
            }
        });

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
                    btn_follow_c.set_label("Following");
                    btn_follow_c.set_icon_name("object-select-symbolic");
                    btn_follow_c.add_css_class("active");
                } else {
                    btn_follow_c.set_label("Follow");
                    btn_follow_c.set_icon_name("list-add-symbolic");
                    btn_follow_c.remove_css_class("active");
                }

                if let Some(ref cb) = *follow_cb.borrow() {
                    cb(artist.id, new_state);
                }
            }
        });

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
            on_back,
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
            "avatar-default-symbolic",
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
            self.btn_follow.set_label("Following");
            self.btn_follow.set_icon_name("object-select-symbolic");
            self.btn_follow.add_css_class("active");
        } else {
            self.btn_follow.set_label("Follow");
            self.btn_follow.set_icon_name("list-add-symbolic");
            self.btn_follow.remove_css_class("active");
        }
    }

    pub fn set_tracks(&self, tracks: Vec<Track>) {
        *self.current_tracks.borrow_mut() = tracks.clone();
        status::clear(&self.tracks_flow);

        if tracks.is_empty() {
            self.tracks_flow.append(&status::message(
                "audio-x-generic-symbolic",
                "No public tracks",
                "",
            ));
            return;
        }

        let handlers = self.row_handlers();
        for (index, track) in tracks.iter().enumerate() {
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
        self.current_tracks.borrow_mut().clear();
        self.name_lbl.set_label("Loading…");
        self.handle_lbl.set_label("");
        self.location_lbl.set_visible(false);
        self.stats_lbl.set_label("");
        self.bio_box.set_visible(false);
        self.set_following(false);
        crate::ui::image_loader::load_into_image(&self.avatar_img, None, "avatar-default-symbolic");
        status::clear(&self.tracks_flow);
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
            queue_next: Rc::clone(&self.on_queue_track),
            select: Rc::clone(&self.on_select_track),
            artist: None,
            stash: Rc::clone(&self.on_stash_track),
            is_stashed: Rc::clone(&self.is_stashed_fn),
        }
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

    pub fn connect_queue_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_queue_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_stash_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_stash_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_stash_checker<F: Fn(u64) -> bool + 'static>(&self, f: F) {
        *self.is_stashed_fn.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_back<F: Fn() + 'static>(&self, f: F) {
        *self.on_back.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_add_to_playlist<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_add_to_playlist.borrow_mut() = Some(Box::new(f));
    }
}
