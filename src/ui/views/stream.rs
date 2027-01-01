use crate::ui::Callback;
use crate::ui::context_menu::QueuePlace;
use crate::ui::icons::{self, Icon};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

use crate::models::track::Track;
use crate::ui::cover_card;
use crate::ui::status;
use crate::ui::track_row::TrackRowHandlers;

pub struct StreamView {
    container: gtk::Box,
    tracks_flow: gtk::Box,
    genre_box: gtk::Box,
    loading_spinner: gtk::Spinner,
    auth_banner: gtk::Box,
    is_authenticated: Rc<std::cell::Cell<bool>>,
    on_play_track: Callback<dyn Fn(Track)>,
    on_play_queue: Callback<dyn Fn(Vec<Track>, usize)>,
    on_like_track: Callback<dyn Fn(Track, bool)>,
    on_select_track: Callback<dyn Fn(Track)>,
    on_genre_change: Callback<dyn Fn(String)>,
    on_queue_track: Callback<dyn Fn(Track, QueuePlace)>,
    on_add_to_playlist: Callback<dyn Fn(Track)>,
    on_artist_click: Callback<dyn Fn(u64)>,
    on_stash_track: Callback<dyn Fn(Track)>,
    is_stashed_fn: Callback<dyn Fn(u64) -> bool>,
    on_refresh: Callback<dyn Fn(String)>,
    on_open_settings: Callback<dyn Fn()>,
    current_genre: Rc<RefCell<String>>,
    current_tracks: Rc<RefCell<Vec<Track>>>,
}

impl Default for StreamView {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamView {
    pub fn new() -> Self {
        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(14)
            .margin_bottom(0)
            .margin_start(20)
            .margin_end(6)
            .hexpand(true)
            .vexpand(true)
            .build();

        // Header and Genre Filter Pills
        let header_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(16)
            .margin_end(14)
            .build();

        let loading_spinner = gtk::Spinner::builder()
            .spinning(false)
            .valign(gtk::Align::Center)
            .build();

        let btn_refresh = gtk::Button::builder()
            .css_classes(["btn-transport"])
            .tooltip_text("Refresh Stream")
            .valign(gtk::Align::Center)
            .build();
        icons::set_on_button(&btn_refresh, Icon::Refresh, false);

        // Genre pills bar
        let genre_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External) // Scrolls, without a bar over the chips
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .min_content_height(34)
            .build();
        crate::ui::smooth_scroll::attach(&genre_scroller);

        let genre_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();

        genre_scroller.set_child(Some(&genre_box));
        header_row.append(&genre_scroller);
        header_row.append(&loading_spinner);
        header_row.append(&btn_refresh);
        container.append(&header_row);

        // Guest-mode banner shown on Personal Stream / Mixed For You when not signed in
        let auth_banner = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_end(14)
            .css_classes(["account-card", "guest-banner"])
            .visible(false)
            .build();

        let banner_lbl = gtk::Label::builder()
            .label(
                "You're browsing as a guest. Sign in to see your own stream, likes and playlists.",
            )
            .css_classes(["track-card-artist"])
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .build();

        let btn_banner_settings = gtk::Button::builder()
            .label("Sign in")
            .css_classes(["filter-chip", "active"])
            .valign(gtk::Align::Center)
            .build();

        auth_banner.append(&banner_lbl);
        auth_banner.append(&btn_banner_settings);
        container.append(&auth_banner);

        // Tracks listing area inside a scrolled window
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .build();
        crate::ui::smooth_scroll::attach(&scrolled);

        let tracks_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .margin_end(14)
            .margin_bottom(20)
            .hexpand(true)
            .build();

        scrolled.set_child(Some(&tracks_flow));
        container.append(&scrolled);

        let is_authenticated = Rc::new(std::cell::Cell::new(false));
        let on_play_track = Rc::new(RefCell::new(None));
        let on_play_queue = Rc::new(RefCell::new(None));
        let on_like_track = Rc::new(RefCell::new(None));
        let on_select_track = Rc::new(RefCell::new(None));
        let on_genre_change = Rc::new(RefCell::new(None));
        let on_queue_track = Rc::new(RefCell::new(None));
        let on_add_to_playlist = Rc::new(RefCell::new(None));
        let on_artist_click = Rc::new(RefCell::new(None));
        let on_stash_track = Rc::new(RefCell::new(None));
        let is_stashed_fn = Rc::new(RefCell::new(None));
        let on_refresh: Callback<dyn Fn(String)> = Rc::new(RefCell::new(None));
        let on_open_settings: Callback<dyn Fn()> = Rc::new(RefCell::new(None));
        let current_genre = Rc::new(RefCell::new("my_stream".to_string()));
        let current_tracks = Rc::new(RefCell::new(Vec::new()));

        let refresh_cb = Rc::clone(&on_refresh);
        let cur_g_ref = Rc::clone(&current_genre);
        btn_refresh.connect_clicked(move |_| {
            let g = cur_g_ref.borrow().clone();
            if let Some(ref cb) = *refresh_cb.borrow() {
                cb(g);
            }
        });

        let open_set_cb = Rc::clone(&on_open_settings);
        btn_banner_settings.connect_clicked(move |_| {
            if let Some(ref cb) = *open_set_cb.borrow() {
                cb();
            }
        });

        let view = Self {
            container,
            tracks_flow,
            genre_box,
            loading_spinner,
            auth_banner,
            is_authenticated,
            on_play_track,
            on_play_queue,
            on_like_track,
            on_select_track,
            on_genre_change,
            on_queue_track,
            on_add_to_playlist,
            on_artist_click,
            on_stash_track,
            is_stashed_fn,
            on_refresh,
            on_open_settings,
            current_genre,
            current_tracks,
        };

        let default_genres = vec![
            ("Personal Stream".to_string(), "my_stream".to_string()),
            ("Mixed For You".to_string(), "mixed_for_you".to_string()),
            ("Trending".to_string(), "trending".to_string()),
        ];
        view.set_genres(default_genres);
        view
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.container
    }

    pub fn set_genres(&self, genres: Vec<(String, String)>) {
        while let Some(child) = self.genre_box.first_child() {
            self.genre_box.remove(&child);
        }

        let cur_key = self.current_genre.borrow().clone();
        let mut has_active = false;

        for (label, key) in genres {
            let is_match = key == cur_key;
            let chip = gtk::Button::builder()
                .label(&label)
                .css_classes(["filter-chip"])
                .build();

            if is_match || (!has_active && (key == "my_stream" || cur_key.is_empty())) {
                chip.add_css_class("active");
                has_active = true;
            }

            chip.set_widget_name(&key);
            let key_str = key.clone();
            let genre_cb = Rc::clone(&self.on_genre_change);
            let current_g = Rc::clone(&self.current_genre);
            let chip_clone = chip.clone();
            let genre_box_clone = self.genre_box.clone();
            let banner_clone = self.auth_banner.clone();
            let auth_clone = Rc::clone(&self.is_authenticated);

            chip.connect_clicked(move |_| {
                let mut child = genre_box_clone.first_child();
                while let Some(w) = child {
                    w.remove_css_class("active");
                    child = w.next_sibling();
                }
                chip_clone.add_css_class("active");
                *current_g.borrow_mut() = key_str.clone();
                let show_guest =
                    !auth_clone.get() && (key_str == "my_stream" || key_str == "mixed_for_you");
                banner_clone.set_visible(show_guest);

                if let Some(ref cb) = *genre_cb.borrow() {
                    cb(key_str.clone());
                }
            });

            self.genre_box.append(&chip);
        }
    }

    pub fn set_authenticated(&self, authenticated: bool) {
        self.is_authenticated.set(authenticated);
        let cur = self.current_genre.borrow().clone();
        let show_guest = !authenticated && (cur == "my_stream" || cur == "mixed_for_you");
        self.auth_banner.set_visible(show_guest);
    }

    /// The category the page starts with.
    pub fn first_genre(&self) -> String {
        self.genre_box
            .first_child()
            .map_or_else(|| self.current_genre(), |chip| chip.widget_name().into())
    }

    /// Switches to a category as if its chip was clicked. Does nothing if it is open already.
    pub fn open_genre(&self, key: &str) {
        if *self.current_genre.borrow() == key {
            return;
        }
        let mut child = self.genre_box.first_child();
        while let Some(chip) = child {
            child = chip.next_sibling();
            if chip.widget_name() == key
                && let Some(chip) = chip.downcast_ref::<gtk::Button>()
            {
                chip.emit_clicked();
                return;
            }
        }
    }

    pub fn current_genre(&self) -> String {
        self.current_genre.borrow().clone()
    }

    pub fn set_loading(&self, loading: bool) {
        self.loading_spinner.set_spinning(loading);
    }

    pub fn set_error(&self) {
        self.current_tracks.borrow_mut().clear();
        status::clear(&self.tracks_flow);
        let genre = Rc::clone(&self.current_genre);
        let refresh = Rc::clone(&self.on_refresh);
        self.tracks_flow.append(&status::error(
            "Couldn't load tracks",
            "Check your connection and try again.",
            move || {
                let genre = genre.borrow().clone();
                if let Some(ref cb) = *refresh.borrow() {
                    cb(genre);
                }
            },
        ));
    }

    /// Replaces the list with loading placeholders, e.g. right after another genre is picked.
    pub fn show_skeleton(&self) {
        self.current_tracks.borrow_mut().clear();
        status::clear(&self.tracks_flow);
        self.tracks_flow.append(&cover_card::skeleton(18));
    }

    pub fn set_tracks(&self, tracks: Vec<Track>) {
        status::clear(&self.tracks_flow);
        *self.current_tracks.borrow_mut() = tracks.clone();

        if tracks.is_empty() {
            self.tracks_flow.append(&status::message(
                Icon::Note,
                "Nothing here right now",
                "Try another category.",
            ));
            return;
        }

        let handlers = TrackRowHandlers {
            play_queue: Rc::clone(&self.on_play_queue),
            like: Rc::clone(&self.on_like_track),
            add_to_playlist: Rc::clone(&self.on_add_to_playlist),
            queue: Rc::clone(&self.on_queue_track),
            select: Rc::clone(&self.on_select_track),
            artist: Some(Rc::clone(&self.on_artist_click)),
            stash: Rc::clone(&self.on_stash_track),
            is_stashed: Rc::clone(&self.is_stashed_fn),
        };
        let grid = cover_card::grid();
        for (index, track) in tracks.iter().enumerate() {
            let card = cover_card::track(&self.current_tracks, index, track, &handlers);
            cover_card::append(&grid, &card);
        }
        self.tracks_flow.append(&grid);
    }

    pub fn connect_stash_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_stash_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_stash_checker<F: Fn(u64) -> bool + 'static>(&self, f: F) {
        *self.is_stashed_fn.borrow_mut() = Some(Box::new(f));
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

    pub fn connect_select_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_select_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_queue_track<F: Fn(Track, QueuePlace) + 'static>(&self, f: F) {
        *self.on_queue_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_artist_click<F: Fn(u64) + 'static>(&self, f: F) {
        *self.on_artist_click.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_genre_change<F: Fn(String) + 'static>(&self, f: F) {
        *self.on_genre_change.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_add_to_playlist<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_add_to_playlist.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_refresh<F: Fn(String) + 'static>(&self, f: F) {
        *self.on_refresh.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_open_settings<F: Fn() + 'static>(&self, f: F) {
        *self.on_open_settings.borrow_mut() = Some(Box::new(f));
    }
}

pub fn format_count(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}
