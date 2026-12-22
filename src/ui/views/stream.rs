use crate::ui::Callback;
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

use crate::api::waveform::generate_synthetic_waveform;
use crate::models::track::Track;
use crate::ui::waveform_widget::WaveformWidget;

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
    on_queue_track: Callback<dyn Fn(Track)>,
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
            .spacing(16)
            .margin_top(16)
            .margin_bottom(16)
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

        let title = gtk::Label::builder()
            .label("Discover & Charts")
            .css_classes(["brand-label"])
            .halign(gtk::Align::Start)
            .build();

        let loading_spinner = gtk::Spinner::builder()
            .spinning(false)
            .halign(gtk::Align::Start)
            .hexpand(true)
            .build();

        let btn_refresh = gtk::Button::builder()
            .icon_name("view-refresh-symbolic")
            .css_classes(["btn-transport"])
            .tooltip_text("Refresh Stream")
            .valign(gtk::Align::Center)
            .build();

        header_row.append(&title);
        header_row.append(&loading_spinner);
        header_row.append(&btn_refresh);
        container.append(&header_row);

        // Genre pills bar
        let genre_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .margin_end(14)
            .min_content_height(40)
            .build();

        let genre_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();

        genre_scroller.set_child(Some(&genre_box));
        container.append(&genre_scroller);

        // Guest-mode banner shown on Personal Stream / Mixed For You when not signed in
        let auth_banner = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_end(14)
            .css_classes(["account-card"])
            .visible(false)
            .build();

        let banner_lbl = gtk::Label::builder()
            .label("Guest mode: sign in via Settings to load your personalized SoundCloud stream, likes, and playlists.")
            .css_classes(["track-card-artist"])
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .build();

        let btn_banner_settings = gtk::Button::builder()
            .label("Open Settings")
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

        let tracks_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_end(14)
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

    pub fn current_genre(&self) -> String {
        self.current_genre.borrow().clone()
    }

    pub fn set_loading(&self, loading: bool) {
        self.loading_spinner.set_spinning(loading);
    }

    pub fn set_error(&self) {
        self.current_tracks.borrow_mut().clear();
        crate::ui::status::clear(&self.tracks_flow);
        let genre = Rc::clone(&self.current_genre);
        let refresh = Rc::clone(&self.on_refresh);
        self.tracks_flow.append(&crate::ui::status::error(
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

    pub fn set_tracks(&self, tracks: Vec<Track>) {
        // Clear existing tracks
        while let Some(child) = self.tracks_flow.first_child() {
            self.tracks_flow.remove(&child);
        }

        *self.current_tracks.borrow_mut() = tracks.clone();

        if tracks.is_empty() {
            let empty_label = gtk::Label::builder()
                .label("No tracks found in this category.")
                .css_classes(["player-artist"])
                .margin_top(40)
                .build();
            self.tracks_flow.append(&empty_label);
            return;
        }

        for (index, track) in tracks.into_iter().enumerate() {
            let card = self.create_track_card(track, index);
            self.tracks_flow.append(&card);
        }
    }

    fn create_track_card(&self, track: Track, index: usize) -> gtk::Box {
        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(14)
            .css_classes(["track-card"])
            .hexpand(true)
            .build();

        // 1. Play button & Artwork Overlay
        let art_overlay = gtk::Overlay::builder()
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .build();

        let art_img = gtk::Image::builder()
            .pixel_size(56)
            .icon_name("audio-x-generic-symbolic")
            .css_classes(["track-card-artwork"])
            .build();

        let art_url = track.thumbnail_url();
        crate::ui::image_loader::load_into_image(
            &art_img,
            art_url.as_deref(),
            "audio-x-generic-symbolic",
        );

        let play_btn = gtk::Button::builder()
            .icon_name("media-playback-start-symbolic")
            .css_classes(["btn-transport-play"])
            .width_request(36)
            .height_request(36)
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .tooltip_text("Play track")
            .build();

        let track_for_play = track.clone();
        let play_cb = Rc::clone(&self.on_play_track);
        let queue_cb = Rc::clone(&self.on_play_queue);
        let cur_tracks_c1 = Rc::clone(&self.current_tracks);
        play_btn.connect_clicked(move |_| {
            if let Some(ref cb) = *queue_cb.borrow() {
                let tracks = cur_tracks_c1.borrow().clone();
                cb(tracks, index);
            } else if let Some(ref cb) = *play_cb.borrow() {
                cb(track_for_play.clone());
            }
        });

        art_overlay.set_child(Some(&art_img));
        art_overlay.add_overlay(&play_btn);
        card.append(&art_overlay);

        // 2. Track Info & Waveform preview
        let content_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .build();

        let title_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();

        let title_lbl = gtk::Label::builder()
            .label(&track.title)
            .css_classes(["track-card-title"])
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .tooltip_text(&track.title)
            .build();

        let duration_lbl = gtk::Label::builder()
            .label(track.duration_formatted())
            .css_classes(["time-label"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::Center)
            .build();

        let is_liked = track.user_favorite.unwrap_or(false);
        let like_btn = gtk::Button::builder()
            .icon_name(if is_liked {
                "starred-symbolic"
            } else {
                "non-starred-symbolic"
            })
            .css_classes(["btn-card-like"])
            .tooltip_text(if is_liked {
                "Unlike track"
            } else {
                "Like track"
            })
            .valign(gtk::Align::Center)
            .build();
        if is_liked {
            like_btn.add_css_class("btn-heart-liked");
        }

        let is_liked_cell = std::cell::Cell::new(is_liked);
        let like_btn_c = like_btn.clone();
        let track_like = track.clone();
        let like_cb = Rc::clone(&self.on_like_track);
        like_btn.connect_clicked(move |_| {
            let next = !is_liked_cell.get();
            is_liked_cell.set(next);
            if next {
                like_btn_c.add_css_class("btn-heart-liked");
                like_btn_c.set_icon_name("starred-symbolic");
                like_btn_c.set_tooltip_text(Some("Unlike track"));
            } else {
                like_btn_c.remove_css_class("btn-heart-liked");
                like_btn_c.set_icon_name("non-starred-symbolic");
                like_btn_c.set_tooltip_text(Some("Like track"));
            }
            if let Some(ref cb) = *like_cb.borrow() {
                cb(track_like.clone(), next);
            }
        });

        let add_pl_btn = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .css_classes(["btn-card-like"])
            .tooltip_text("Add to Playlist")
            .valign(gtk::Align::Center)
            .build();
        let track_add_pl = track.clone();
        let add_pl_btn_cb = Rc::clone(&self.on_add_to_playlist);
        add_pl_btn.connect_clicked(move |_| {
            if let Some(ref cb) = *add_pl_btn_cb.borrow() {
                cb(track_add_pl.clone());
            }
        });

        title_row.append(&title_lbl);
        title_row.append(&like_btn);
        title_row.append(&add_pl_btn);
        title_row.append(&duration_lbl);

        let artist_lbl = gtk::Label::builder()
            .label(track.artist_name())
            .css_classes(["track-card-artist"])
            .halign(gtk::Align::Start)
            .build();

        // Waveform preview
        let wave = WaveformWidget::new(32);
        let samples = generate_synthetic_waveform(track.id, 90);
        wave.set_samples(samples);

        // Engagement stats
        let stats_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(16)
            .build();

        let plays_text = format!("{} plays", format_count(track.playback_count.unwrap_or(0)));
        let likes_text = format!("{} likes", format_count(track.likes_count.unwrap_or(0)));
        let reposts_text = format!("{} reposts", format_count(track.reposts_count.unwrap_or(0)));
        let comments_text = format!(
            "{} comments",
            format_count(track.comment_count.unwrap_or(0))
        );

        for text in [plays_text, likes_text, reposts_text, comments_text] {
            let stat_lbl = gtk::Label::builder()
                .label(&text)
                .css_classes(["track-card-stats"])
                .build();
            stats_row.append(&stat_lbl);
        }

        content_box.append(&title_row);
        content_box.append(&artist_lbl);
        content_box.append(wave.widget());
        content_box.append(&stats_row);

        card.append(&content_box);

        // Make artwork and waveform clickable to play track immediately
        let click_gesture = gtk::GestureClick::new();
        let track_for_play_card = track.clone();
        let play_cb_card = Rc::clone(&self.on_play_track);
        let queue_cb_card = Rc::clone(&self.on_play_queue);
        let cur_tracks_c2 = Rc::clone(&self.current_tracks);
        click_gesture.connect_pressed(move |_g, _n, _x, _y| {
            if let Some(ref cb) = *queue_cb_card.borrow() {
                let tracks = cur_tracks_c2.borrow().clone();
                cb(tracks, index);
            } else if let Some(ref cb) = *play_cb_card.borrow() {
                cb(track_for_play_card.clone());
            }
        });
        art_overlay.add_controller(click_gesture);

        let wave_gesture = gtk::GestureClick::new();
        let track_for_play_wave = track.clone();
        let play_cb_wave = Rc::clone(&self.on_play_track);
        let queue_cb_wave = Rc::clone(&self.on_play_queue);
        let cur_tracks_c3 = Rc::clone(&self.current_tracks);
        wave_gesture.connect_pressed(move |_g, _n, _x, _y| {
            if let Some(ref cb) = *queue_cb_wave.borrow() {
                let tracks = cur_tracks_c3.borrow().clone();
                cb(tracks, index);
            } else if let Some(ref cb) = *play_cb_wave.borrow() {
                cb(track_for_play_wave.clone());
            }
        });
        wave.widget().add_controller(wave_gesture);

        // Click title to view comments & track details
        let title_gesture = gtk::GestureClick::new();
        let track_for_detail = track.clone();
        let detail_cb = Rc::clone(&self.on_select_track);
        title_gesture.connect_pressed(move |_g, _n, _x, _y| {
            if let Some(ref cb) = *detail_cb.borrow() {
                cb(track_for_detail.clone());
            }
        });
        title_lbl.add_controller(title_gesture);
        title_lbl.set_tooltip_text(Some("Click title to view comments & details"));

        // Right-click context menu
        let play_cb_ctx = Rc::clone(&self.on_play_track);
        let queue_cb_ctx = Rc::clone(&self.on_play_queue);
        let cur_tracks_ctx = Rc::clone(&self.current_tracks);
        let q_up_next_ctx = Rc::clone(&self.on_queue_track);
        let add_pl_ctx = Rc::clone(&self.on_add_to_playlist);
        let detail_cb_ctx = Rc::clone(&self.on_select_track);
        let artist_cb_ctx = Rc::clone(&self.on_artist_click);
        let like_cb_ctx = Rc::clone(&self.on_like_track);
        let stash_cb_ctx = Rc::clone(&self.on_stash_track);
        let is_st_ctx = Rc::clone(&self.is_stashed_fn);

        let actions = crate::ui::context_menu::TrackActions {
            on_play: Some(Rc::new(move |t| {
                if let Some(ref cb) = *queue_cb_ctx.borrow() {
                    let tracks = cur_tracks_ctx.borrow().clone();
                    cb(tracks, index);
                } else if let Some(ref cb) = *play_cb_ctx.borrow() {
                    cb(t);
                }
            })),
            on_add_to_queue: Some(Rc::new(move |t| {
                if let Some(ref cb) = *q_up_next_ctx.borrow() {
                    cb(t);
                }
            })),
            on_add_to_playlist: Some(Rc::new(move |t| {
                if let Some(ref cb) = *add_pl_ctx.borrow() {
                    cb(t);
                }
            })),
            on_view_details: Some(Rc::new(move |t| {
                if let Some(ref cb) = *detail_cb_ctx.borrow() {
                    cb(t);
                }
            })),
            on_artist_profile: Some(Rc::new(move |uid| {
                if let Some(ref cb) = *artist_cb_ctx.borrow() {
                    cb(uid);
                }
            })),
            on_toggle_like: Some(Rc::new(move |t, s| {
                if let Some(ref cb) = *like_cb_ctx.borrow() {
                    cb(t, s);
                }
            })),
            on_stash_toggle: Some(Rc::new(move |t| {
                if let Some(ref cb) = *stash_cb_ctx.borrow() {
                    cb(t);
                }
            })),
            is_stashed: Some(Rc::new(move |id| {
                if let Some(ref cb) = *is_st_ctx.borrow() {
                    cb(id)
                } else {
                    false
                }
            })),
        };
        crate::ui::context_menu::attach_track_context_menu(&card, Rc::new(track), actions);

        card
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

    pub fn connect_queue_track<F: Fn(Track) + 'static>(&self, f: F) {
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
