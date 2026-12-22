use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

use crate::models::playlist::{CreatePlaylistPayload, Playlist};
use crate::models::track::Track;

pub struct PlaylistView {
    container: gtk::Box,
    view_stack: gtk::Stack,
    playlists_flow: gtk::Box,
    // Detail view widgets
    detail_artwork: gtk::Image,
    detail_title: gtk::Label,
    detail_author: gtk::Label,
    detail_meta: gtk::Label,
    detail_tracks_flow: gtk::Box,
    detail_spinner: gtk::Spinner,
    btn_shuffle: gtk::ToggleButton,
    btn_unlike_playlist: gtk::Button,
    current_detail_playlist: Rc<RefCell<Option<Playlist>>>,
    is_authenticated: Rc<std::cell::Cell<bool>>,
    current_user_id: Rc<std::cell::Cell<Option<u64>>>,
    // Callbacks
    on_play_track: Rc<RefCell<Option<Box<dyn Fn(Track)>>>>,
    on_play_queue: Rc<RefCell<Option<Box<dyn Fn(Vec<Track>, usize)>>>>,
    on_like_track: Rc<RefCell<Option<Box<dyn Fn(Track, bool)>>>>,
    on_unlike_playlist: Rc<RefCell<Option<Box<dyn Fn(u64, bool)>>>>,
    on_select_playlist: Rc<RefCell<Option<Box<dyn Fn(u64)>>>>,
    on_create_playlist: Rc<RefCell<Option<Box<dyn Fn(CreatePlaylistPayload)>>>>,
    on_queue_track: Rc<RefCell<Option<Box<dyn Fn(Track)>>>>,
    on_add_to_playlist: Rc<RefCell<Option<Box<dyn Fn(Track)>>>>,
    on_remove_track: Rc<RefCell<Option<Box<dyn Fn(u64, u64)>>>>,
    on_refresh_list: Rc<RefCell<Option<Box<dyn Fn()>>>>,
    on_refresh_detail: Rc<RefCell<Option<Box<dyn Fn(u64)>>>>,
    on_select_track: Rc<RefCell<Option<Box<dyn Fn(Track)>>>>,
    on_artist_click: Rc<RefCell<Option<Box<dyn Fn(u64)>>>>,
    on_stash_track: Rc<RefCell<Option<Box<dyn Fn(Track)>>>>,
    is_stashed_fn: Rc<RefCell<Option<Box<dyn Fn(u64) -> bool>>>>,
}

impl PlaylistView {
    pub fn new() -> Self {
        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .hexpand(true)
            .vexpand(true)
            .build();

        let view_stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(120)
            .hexpand(true)
            .vexpand(true)
            .build();

        // ==========================================
        // PAGE 1: PLAYLISTS GRID / LIST
        // ==========================================
        let list_page = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .hexpand(true)
            .vexpand(true)
            .build();

        let list_header = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_end(14)
            .build();

        let title = gtk::Label::builder()
            .label("Your Playlists & Sets")
            .css_classes(["brand-label"])
            .halign(gtk::Align::Start)
            .hexpand(true)
            .build();

        let btn_refresh_list = gtk::Button::builder()
            .icon_name("view-refresh-symbolic")
            .css_classes(["btn-transport"])
            .tooltip_text("Refresh playlists from SoundCloud")
            .valign(gtk::Align::Center)
            .build();

        let btn_new_playlist = gtk::Button::builder()
            .label("+ New Playlist")
            .css_classes(["filter-chip", "active"])
            .build();

        list_header.append(&title);
        list_header.append(&btn_refresh_list);
        list_header.append(&btn_new_playlist);
        list_page.append(&list_header);

        let scrolled_list = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .build();

        let playlists_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .margin_end(14)
            .hexpand(true)
            .build();

        scrolled_list.set_child(Some(&playlists_flow));
        list_page.append(&scrolled_list);

        // ==========================================
        // PAGE 2: PLAYLIST DETAIL VIEW
        // ==========================================
        let detail_page = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .hexpand(true)
            .vexpand(true)
            .build();

        // Top navigation bar: "← Back to Playlists"
        let detail_nav_bar = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();

        let btn_back = gtk::Button::builder()
            .label("Back to Playlists")
            .icon_name("go-previous-symbolic")
            .css_classes(["filter-chip"])
            .build();

        let detail_spinner = gtk::Spinner::builder()
            .spinning(false)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .halign(gtk::Align::Start)
            .build();

        let btn_refresh_detail = gtk::Button::builder()
            .icon_name("view-refresh-symbolic")
            .css_classes(["btn-transport"])
            .tooltip_text("Refresh tracks from SoundCloud")
            .margin_end(14)
            .valign(gtk::Align::Center)
            .build();

        detail_nav_bar.append(&btn_back);
        detail_nav_bar.append(&detail_spinner);
        detail_nav_bar.append(&btn_refresh_detail);
        detail_page.append(&detail_nav_bar);

        // Playlist Hero Card
        let hero_card = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(18)
            .margin_end(14)
            .css_classes(["account-card"])
            .build();

        let detail_artwork = gtk::Image::builder()
            .pixel_size(110)
            .icon_name("media-playlist-consecutive-symbolic")
            .css_classes(["player-artwork"])
            .build();

        let hero_meta = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();

        let detail_title = gtk::Label::builder()
            .label("Playlist Title")
            .css_classes(["brand-label"])
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let detail_author = gtk::Label::builder()
            .label("Curator")
            .css_classes(["track-card-artist"])
            .halign(gtk::Align::Start)
            .build();

        let detail_meta = gtk::Label::builder()
            .label("0 tracks")
            .css_classes(["time-label"])
            .halign(gtk::Align::Start)
            .build();

        let current_detail_playlist: Rc<RefCell<Option<Playlist>>> = Rc::new(RefCell::new(None));
        let is_authenticated = Rc::new(std::cell::Cell::new(false));
        let current_user_id: Rc<std::cell::Cell<Option<u64>>> = Rc::new(std::cell::Cell::new(None));
        let on_play_track: Rc<RefCell<Option<Box<dyn Fn(Track)>>>> = Rc::new(RefCell::new(None));
        let on_play_queue: Rc<RefCell<Option<Box<dyn Fn(Vec<Track>, usize)>>>> =
            Rc::new(RefCell::new(None));
        let on_like_track: Rc<RefCell<Option<Box<dyn Fn(Track, bool)>>>> =
            Rc::new(RefCell::new(None));
        let on_unlike_playlist: Rc<RefCell<Option<Box<dyn Fn(u64, bool)>>>> =
            Rc::new(RefCell::new(None));
        let on_select_playlist: Rc<RefCell<Option<Box<dyn Fn(u64)>>>> = Rc::new(RefCell::new(None));
        let on_create_playlist: Rc<RefCell<Option<Box<dyn Fn(CreatePlaylistPayload)>>>> =
            Rc::new(RefCell::new(None));
        let on_queue_track: Rc<RefCell<Option<Box<dyn Fn(Track)>>>> = Rc::new(RefCell::new(None));
        let on_add_to_playlist: Rc<RefCell<Option<Box<dyn Fn(Track)>>>> =
            Rc::new(RefCell::new(None));
        let on_remove_track: Rc<RefCell<Option<Box<dyn Fn(u64, u64)>>>> =
            Rc::new(RefCell::new(None));
        let on_refresh_list: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::new(RefCell::new(None));
        let on_refresh_detail: Rc<RefCell<Option<Box<dyn Fn(u64)>>>> = Rc::new(RefCell::new(None));
        let on_select_track: Rc<RefCell<Option<Box<dyn Fn(Track)>>>> = Rc::new(RefCell::new(None));
        let on_artist_click: Rc<RefCell<Option<Box<dyn Fn(u64)>>>> = Rc::new(RefCell::new(None));
        let on_stash_track: Rc<RefCell<Option<Box<dyn Fn(Track)>>>> = Rc::new(RefCell::new(None));
        let is_stashed_fn: Rc<RefCell<Option<Box<dyn Fn(u64) -> bool>>>> =
            Rc::new(RefCell::new(None));

        let ref_list_cb = Rc::clone(&on_refresh_list);
        btn_refresh_list.connect_clicked(move |_| {
            if let Some(ref cb) = *ref_list_cb.borrow() {
                cb();
            }
        });

        let ref_det_cb = Rc::clone(&on_refresh_detail);
        let ref_det_pl = Rc::clone(&current_detail_playlist);
        btn_refresh_detail.connect_clicked(move |_| {
            let pl_id_opt = ref_det_pl.borrow().as_ref().map(|p| p.id);
            if let Some(pl_id) = pl_id_opt {
                if let Some(ref cb) = *ref_det_cb.borrow() {
                    cb(pl_id);
                }
            }
        });

        let play_actions_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .build();

        let btn_shuffle = gtk::ToggleButton::builder()
            .icon_name("media-playlist-shuffle-symbolic")
            .css_classes(["filter-chip"])
            .tooltip_text("Shuffle: OFF (sequential playback order)")
            .height_request(36)
            .build();

        btn_shuffle.connect_toggled(|btn| {
            if btn.is_active() {
                btn.add_css_class("active");
                btn.set_tooltip_text(Some("Shuffle: ON (random playback order)"));
            } else {
                btn.remove_css_class("active");
                btn.set_tooltip_text(Some("Shuffle: OFF (sequential playback order)"));
            }
        });

        let btn_play_all = gtk::Button::builder()
            .label("Play All")
            .icon_name("media-playback-start-symbolic")
            .css_classes(["btn-pill-play"])
            .height_request(36)
            .build();

        let cur_pl_clone = Rc::clone(&current_detail_playlist);
        let play_q_cb = Rc::clone(&on_play_queue);
        let btn_shuffle_c = btn_shuffle.clone();
        btn_play_all.connect_clicked(move |_| {
            let tracks_opt = cur_pl_clone
                .borrow()
                .as_ref()
                .filter(|pl| !pl.tracks.is_empty())
                .map(|pl| pl.tracks.clone());
            if let Some(tracks) = tracks_opt {
                if let Some(ref cb) = *play_q_cb.borrow() {
                    let is_shuffle = btn_shuffle_c.is_active();
                    let start_idx = if is_shuffle && tracks.len() > 1 {
                        fastrand::usize(..tracks.len())
                    } else {
                        0
                    };
                    cb(tracks, start_idx);
                }
            }
        });

        let btn_unlike_playlist = gtk::Button::builder()
            .label("Unlike")
            .icon_name("starred-symbolic")
            .css_classes(["filter-chip", "active"])
            .tooltip_text("Unlike and remove this playlist from your library")
            .height_request(36)
            .build();

        let cur_pl_unlike = Rc::clone(&current_detail_playlist);
        let cur_uid_unlike = Rc::clone(&current_user_id);
        let unlike_cb = Rc::clone(&on_unlike_playlist);
        let vs_clone2 = view_stack.clone();
        let cont_del = container.clone();
        btn_unlike_playlist.connect_clicked(move |_| {
            let pl_info = cur_pl_unlike.borrow().as_ref().map(|pl| {
                let is_owned = pl.owner_id().is_some() && pl.owner_id() == cur_uid_unlike.get();
                (pl.id, pl.title.clone(), is_owned)
            });
            if let Some((id, title, is_owned)) = pl_info {
                if is_owned {
                    let cb_c = Rc::clone(&unlike_cb);
                    let vs_c = vs_clone2.clone();
                    show_confirm_delete_playlist_dialog(&cont_del, &title, move || {
                        if let Some(ref cb) = *cb_c.borrow() {
                            cb(id, true);
                        }
                        vs_c.set_visible_child_name("list");
                    });
                } else {
                    if let Some(ref cb) = *unlike_cb.borrow() {
                        cb(id, false);
                    }
                    vs_clone2.set_visible_child_name("list");
                }
            }
        });

        play_actions_row.append(&btn_play_all);
        play_actions_row.append(&btn_shuffle);
        play_actions_row.append(&btn_unlike_playlist);

        hero_meta.append(&detail_title);
        hero_meta.append(&detail_author);
        hero_meta.append(&detail_meta);
        hero_meta.append(&play_actions_row);

        hero_card.append(&detail_artwork);
        hero_card.append(&hero_meta);
        detail_page.append(&hero_card);

        // Scrolled tracks list in playlist
        let scrolled_tracks = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .build();

        let detail_tracks_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_end(14)
            .hexpand(true)
            .build();

        scrolled_tracks.set_child(Some(&detail_tracks_flow));
        detail_page.append(&scrolled_tracks);

        view_stack.add_named(&list_page, Some("list"));
        view_stack.add_named(&detail_page, Some("detail"));
        view_stack.set_visible_child_name("list");
        container.append(&view_stack);

        // Connect Back button
        let vs_clone = view_stack.clone();
        btn_back.connect_clicked(move |_| {
            vs_clone.set_visible_child_name("list");
        });

        // Connect New Playlist dialog
        let create_cb = Rc::clone(&on_create_playlist);
        let cont_clone = container.clone();
        btn_new_playlist.connect_clicked(move |_| {
            show_create_playlist_dialog(&cont_clone, Rc::clone(&create_cb));
        });

        Self {
            container,
            view_stack,
            playlists_flow,
            detail_artwork,
            detail_title,
            detail_author,
            detail_meta,
            detail_tracks_flow,
            detail_spinner,
            btn_shuffle,
            btn_unlike_playlist,
            current_detail_playlist,
            is_authenticated,
            current_user_id,
            on_play_track,
            on_play_queue,
            on_like_track,
            on_unlike_playlist,
            on_select_playlist,
            on_create_playlist,
            on_queue_track,
            on_add_to_playlist,
            on_remove_track,
            on_refresh_list,
            on_refresh_detail,
            on_select_track,
            on_artist_click,
            on_stash_track,
            is_stashed_fn,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.container
    }

    pub fn set_authenticated(&self, authenticated: bool) {
        self.is_authenticated.set(authenticated);
    }

    pub fn set_current_user_id(&self, user_id: Option<u64>) {
        self.current_user_id.set(user_id);
    }

    pub fn is_detail_visible(&self) -> bool {
        self.view_stack.visible_child_name().as_deref() == Some("detail")
    }

    pub fn current_detail_playlist_id(&self) -> Option<u64> {
        self.current_detail_playlist.borrow().as_ref().map(|p| p.id)
    }

    pub fn set_playlists(&self, playlists: Vec<Playlist>) {
        while let Some(child) = self.playlists_flow.first_child() {
            self.playlists_flow.remove(&child);
        }

        if playlists.is_empty() {
            let msg = if self.is_authenticated.get() {
                "You have no playlists yet. Click '+ New Playlist' to create one."
            } else {
                "Sign in to your SoundCloud account in Settings to view and sync your playlists."
            };
            let empty_lbl = gtk::Label::builder()
                .label(msg)
                .css_classes(["player-artist"])
                .margin_top(40)
                .wrap(true)
                .build();
            self.playlists_flow.append(&empty_lbl);
            return;
        }

        for playlist in playlists {
            let card = self.create_playlist_card(playlist);
            self.playlists_flow.append(&card);
        }
    }

    fn create_playlist_card(&self, playlist: Playlist) -> gtk::Box {
        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(14)
            .css_classes(["track-card"])
            .hexpand(true)
            .build();

        // 1. Clickable area for opening the playlist
        let click_area = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(14)
            .hexpand(true)
            .build();

        // Cover artwork
        let cover_img = gtk::Image::builder()
            .pixel_size(56)
            .icon_name("media-playlist-consecutive-symbolic")
            .css_classes(["track-card-artwork"])
            .valign(gtk::Align::Center)
            .build();

        let cover_url = playlist.cover_url();
        crate::ui::image_loader::load_into_image(
            &cover_img,
            cover_url.as_deref(),
            "media-playlist-consecutive-symbolic",
        );

        // Info box
        let info_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(3)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();

        let title_lbl = gtk::Label::builder()
            .label(&playlist.title)
            .css_classes(["track-card-title"])
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .tooltip_text(&playlist.title)
            .build();

        let count = playlist.track_count.unwrap_or(playlist.tracks.len() as u64);
        let author_str = format!("{} • {} tracks", playlist.author_name(), count);
        let author_lbl = gtk::Label::builder()
            .label(&author_str)
            .css_classes(["track-card-artist"])
            .halign(gtk::Align::Start)
            .build();

        info_box.append(&title_lbl);
        info_box.append(&author_lbl);

        click_area.append(&cover_img);
        click_area.append(&info_box);

        // Click on click_area opens detail view
        let click_gesture = gtk::GestureClick::new();
        let pl_id = playlist.id;
        let select_cb = Rc::clone(&self.on_select_playlist);
        click_gesture.connect_pressed(move |_g, _n, _x, _y| {
            if let Some(ref cb) = *select_cb.borrow() {
                cb(pl_id);
            }
        });
        click_area.add_controller(click_gesture);

        // 2. Delete (if owned) or Unlike (if saved) button & Open button indicator
        let is_owned =
            playlist.owner_id().is_some() && playlist.owner_id() == self.current_user_id.get();
        let unlike_btn = if is_owned {
            gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .css_classes(["btn-card-like"])
                .valign(gtk::Align::Center)
                .tooltip_text("Delete playlist from SoundCloud")
                .build()
        } else {
            gtk::Button::builder()
                .icon_name("starred-symbolic")
                .css_classes(["btn-card-like", "btn-heart-liked"])
                .valign(gtk::Align::Center)
                .tooltip_text("Unlike and remove playlist")
                .build()
        };

        let pl_id_unlike = playlist.id;
        let pl_title_del = playlist.title.clone();
        let unlike_cb = Rc::clone(&self.on_unlike_playlist);
        let card_weak = card.downgrade();
        let cont_card_del = self.container.clone();
        unlike_btn.connect_clicked(move |_| {
            if is_owned {
                let cb_c = Rc::clone(&unlike_cb);
                let cw = card_weak.clone();
                show_confirm_delete_playlist_dialog(&cont_card_del, &pl_title_del, move || {
                    if let Some(c) = cw.upgrade() {
                        c.set_visible(false);
                    }
                    if let Some(ref cb) = *cb_c.borrow() {
                        cb(pl_id_unlike, true);
                    }
                });
            } else {
                if let Some(c) = card_weak.upgrade() {
                    c.set_visible(false);
                }
                if let Some(ref cb) = *unlike_cb.borrow() {
                    cb(pl_id_unlike, false);
                }
            }
        });

        let open_btn = gtk::Button::builder()
            .icon_name("go-next-symbolic")
            .css_classes(["btn-transport"])
            .valign(gtk::Align::Center)
            .tooltip_text("Open playlist")
            .build();

        let pl_id2 = playlist.id;
        let select_cb2 = Rc::clone(&self.on_select_playlist);
        open_btn.connect_clicked(move |_| {
            if let Some(ref cb) = *select_cb2.borrow() {
                cb(pl_id2);
            }
        });

        card.append(&click_area);
        card.append(&unlike_btn);
        card.append(&open_btn);

        card
    }

    /// Sets and opens the playlist detail view with all tracks
    pub fn open_playlist_detail(&self, playlist: Playlist) {
        let is_owned =
            playlist.owner_id().is_some() && playlist.owner_id() == self.current_user_id.get();
        let playlist_id = playlist.id;
        *self.current_detail_playlist.borrow_mut() = Some(playlist.clone());

        self.detail_title.set_label(&playlist.title);
        self.detail_author
            .set_label(&format!("By {}", playlist.author_name()));

        let count = playlist.track_count.unwrap_or(playlist.tracks.len() as u64);
        let visibility = if playlist.is_public == Some(false) {
            "Private Playlist"
        } else {
            "Playlist"
        };
        self.detail_meta
            .set_label(&format!("{} • {} tracks", visibility, count));

        if is_owned {
            self.btn_unlike_playlist.set_label("Delete Playlist");
            self.btn_unlike_playlist
                .set_icon_name("user-trash-symbolic");
            self.btn_unlike_playlist.remove_css_class("active");
            self.btn_unlike_playlist
                .set_tooltip_text(Some("Permanently delete this playlist from SoundCloud"));
        } else {
            self.btn_unlike_playlist.set_label("Unlike");
            self.btn_unlike_playlist.set_icon_name("starred-symbolic");
            self.btn_unlike_playlist.add_css_class("active");
            self.btn_unlike_playlist
                .set_tooltip_text(Some("Unlike and remove this playlist from your library"));
        }

        let cover_url = playlist.cover_url();
        crate::ui::image_loader::load_into_image(
            &self.detail_artwork,
            cover_url.as_deref(),
            "media-playlist-consecutive-symbolic",
        );

        // Populate all tracks
        while let Some(child) = self.detail_tracks_flow.first_child() {
            self.detail_tracks_flow.remove(&child);
        }

        if playlist.tracks.is_empty() {
            let empty_lbl = gtk::Label::builder()
                .label("This playlist has no tracks yet. Right-click any track and choose 'Add to Playlist...' to add tracks.")
                .css_classes(["player-artist"])
                .margin_top(20)
                .wrap(true)
                .build();
            self.detail_tracks_flow.append(&empty_lbl);
        } else {
            let all_tracks = playlist.tracks.clone();
            for (idx, track) in playlist.tracks.iter().enumerate() {
                let row = self.create_detail_track_row(
                    track.clone(),
                    idx,
                    all_tracks.clone(),
                    playlist_id,
                    is_owned,
                );
                self.detail_tracks_flow.append(&row);
            }
        }

        self.view_stack.set_visible_child_name("detail");
    }

    fn create_detail_track_row(
        &self,
        track: Track,
        index: usize,
        all_tracks: Vec<Track>,
        playlist_id: u64,
        is_owned: bool,
    ) -> gtk::Box {
        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["track-card"])
            .hexpand(true)
            .build();

        // 1. Track Index
        let idx_lbl = gtk::Label::builder()
            .label(&format!("{:02}", index + 1))
            .css_classes(["time-label"])
            .width_chars(3)
            .valign(gtk::Align::Center)
            .build();

        // 2. Play button
        let play_btn = gtk::Button::builder()
            .icon_name("media-playback-start-symbolic")
            .css_classes(["btn-transport"])
            .valign(gtk::Align::Center)
            .build();

        let queue_cb = Rc::clone(&self.on_play_queue);
        let all_tracks_clone = all_tracks.clone();
        play_btn.connect_clicked(move |_| {
            if let Some(ref cb) = *queue_cb.borrow() {
                cb(all_tracks_clone.clone(), index);
            }
        });

        // 3. Title & Artist
        let meta_vbox = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk::Align::Center)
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

        let artist_lbl = gtk::Label::builder()
            .label(track.artist_name())
            .css_classes(["track-card-artist"])
            .halign(gtk::Align::Start)
            .build();

        meta_vbox.append(&title_lbl);
        meta_vbox.append(&artist_lbl);

        // 4. Like button
        let is_liked = track.user_favorite.unwrap_or(false);
        let like_icon = if is_liked {
            "starred-symbolic"
        } else {
            "non-starred-symbolic"
        };
        let like_tooltip = if is_liked {
            "Unlike track"
        } else {
            "Like track"
        };

        let like_btn = gtk::Button::builder()
            .icon_name(like_icon)
            .css_classes(["btn-card-like"])
            .valign(gtk::Align::Center)
            .tooltip_text(like_tooltip)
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

        // 5. Duration
        let dur_lbl = gtk::Label::builder()
            .label(&track.duration_formatted())
            .css_classes(["time-label"])
            .valign(gtk::Align::Center)
            .build();

        let click_area = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .hexpand(true)
            .build();

        click_area.append(&idx_lbl);
        click_area.append(&play_btn);
        click_area.append(&meta_vbox);

        // Click click_area to play
        let row_gesture = gtk::GestureClick::new();
        let queue_cb2 = Rc::clone(&self.on_play_queue);
        let all_tracks_clone2 = all_tracks;
        row_gesture.connect_pressed(move |_g, _n, _x, _y| {
            if let Some(ref cb) = *queue_cb2.borrow() {
                cb(all_tracks_clone2.clone(), index);
            }
        });
        click_area.add_controller(row_gesture);

        let add_pl_btn = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .css_classes(["btn-card-like"])
            .valign(gtk::Align::Center)
            .tooltip_text("Add to Playlist")
            .build();
        let track_add_pl = track.clone();
        let add_pl_btn_cb = Rc::clone(&self.on_add_to_playlist);
        add_pl_btn.connect_clicked(move |_| {
            if let Some(ref cb) = *add_pl_btn_cb.borrow() {
                cb(track_add_pl.clone());
            }
        });

        row.append(&click_area);
        row.append(&like_btn);
        row.append(&add_pl_btn);
        if is_owned {
            let rem_btn = gtk::Button::builder()
                .icon_name("list-remove-symbolic")
                .css_classes(["btn-card-like"])
                .valign(gtk::Align::Center)
                .tooltip_text("Remove track from playlist")
                .build();
            let rem_cb = Rc::clone(&self.on_remove_track);
            let tid = track.id;
            let row_weak = row.downgrade();
            rem_btn.connect_clicked(move |_| {
                if let Some(r) = row_weak.upgrade() {
                    r.set_visible(false);
                }
                if let Some(ref cb) = *rem_cb.borrow() {
                    cb(playlist_id, tid);
                }
            });
            row.append(&rem_btn);
        }
        row.append(&dur_lbl);

        // Right-click context menu
        let play_cb_ctx = Rc::clone(&self.on_play_track);
        let queue_cb_ctx = Rc::clone(&self.on_queue_track);
        let add_pl_ctx = Rc::clone(&self.on_add_to_playlist);
        let like_cb_ctx = Rc::clone(&self.on_like_track);
        let detail_cb_ctx = Rc::clone(&self.on_select_track);
        let artist_cb_ctx = Rc::clone(&self.on_artist_click);
        let stash_cb_ctx = Rc::clone(&self.on_stash_track);
        let is_st_ctx = Rc::clone(&self.is_stashed_fn);

        let actions = crate::ui::context_menu::TrackActions {
            on_play: Some(Rc::new(move |t| {
                if let Some(ref cb) = *play_cb_ctx.borrow() {
                    cb(t);
                }
            })),
            on_add_to_queue: Some(Rc::new(move |t| {
                if let Some(ref cb) = *queue_cb_ctx.borrow() {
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
            on_artist_profile: Some(Rc::new(move |u| {
                if let Some(ref cb) = *artist_cb_ctx.borrow() {
                    cb(u);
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
        crate::ui::context_menu::attach_track_context_menu(&row, track, actions);

        row
    }

    pub fn set_loading(&self, loading: bool) {
        self.detail_spinner.set_spinning(loading);
    }

    pub fn set_shuffle_active(&self, active: bool) {
        if self.btn_shuffle.is_active() != active {
            self.btn_shuffle.set_active(active);
        }
    }

    pub fn connect_shuffle_toggled<F: Fn(bool) + 'static>(&self, f: F) {
        self.btn_shuffle.connect_toggled(move |btn| {
            f(btn.is_active());
        });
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

    pub fn connect_unlike_playlist<F: Fn(u64, bool) + 'static>(&self, f: F) {
        *self.on_unlike_playlist.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_add_to_playlist<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_add_to_playlist.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_remove_track<F: Fn(u64, u64) + 'static>(&self, f: F) {
        *self.on_remove_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_refresh_list<F: Fn() + 'static>(&self, f: F) {
        *self.on_refresh_list.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_refresh_detail<F: Fn(u64) + 'static>(&self, f: F) {
        *self.on_refresh_detail.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_select_playlist<F: Fn(u64) + 'static>(&self, f: F) {
        *self.on_select_playlist.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_create_playlist<F: Fn(CreatePlaylistPayload) + 'static>(&self, f: F) {
        *self.on_create_playlist.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_queue_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_queue_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_select_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_select_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_artist_click<F: Fn(u64) + 'static>(&self, f: F) {
        *self.on_artist_click.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_stash_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_stash_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_stash_checker<F: Fn(u64) -> bool + 'static>(&self, f: F) {
        *self.is_stashed_fn.borrow_mut() = Some(Box::new(f));
    }
}

fn show_create_playlist_dialog(
    parent: &gtk::Box,
    on_create: Rc<RefCell<Option<Box<dyn Fn(CreatePlaylistPayload)>>>>,
) {
    let window = parent.root().and_downcast::<gtk::Window>();
    let dialog = gtk::Window::builder()
        .title("Create New Playlist")
        .modal(true)
        .transient_for(window.as_ref().unwrap())
        .default_width(380)
        .default_height(240)
        .css_classes(["account-card"])
        .build();

    let vbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();

    let lbl = gtk::Label::builder()
        .label("Playlist Title")
        .css_classes(["track-card-title"])
        .halign(gtk::Align::Start)
        .build();

    let title_entry = gtk::Entry::builder()
        .placeholder_text("e.g. My Favorites")
        .css_classes(["sc-search-entry"])
        .build();

    let desc_lbl = gtk::Label::builder()
        .label("Description (optional)")
        .css_classes(["track-card-artist"])
        .halign(gtk::Align::Start)
        .build();

    let desc_entry = gtk::Entry::builder()
        .placeholder_text("Description...")
        .css_classes(["sc-search-entry"])
        .build();

    let check_private = gtk::CheckButton::builder()
        .label("Private Playlist")
        .active(false)
        .build();

    let btn_submit = gtk::Button::builder()
        .label("Create Playlist")
        .css_classes(["filter-chip", "active"])
        .build();

    let diag_clone = dialog.clone();
    let title_clone = title_entry.clone();
    let desc_clone = desc_entry.clone();
    let priv_clone = check_private.clone();

    btn_submit.connect_clicked(move |_| {
        let t = title_clone.text().trim().to_string();
        if !t.is_empty() {
            let desc = desc_clone.text().trim().to_string();
            let is_priv = priv_clone.is_active();
            let payload = CreatePlaylistPayload {
                title: t,
                description: if desc.is_empty() { None } else { Some(desc) },
                sharing: if is_priv {
                    "private".to_string()
                } else {
                    "public".to_string()
                },
                tracks: Vec::new(),
            };
            if let Some(ref cb) = *on_create.borrow() {
                cb(payload);
            }
        }
        diag_clone.close();
    });

    vbox.append(&lbl);
    vbox.append(&title_entry);
    vbox.append(&desc_lbl);
    vbox.append(&desc_entry);
    vbox.append(&check_private);
    vbox.append(&btn_submit);

    dialog.set_child(Some(&vbox));
    dialog.present();
}

fn show_confirm_delete_playlist_dialog<F: Fn() + 'static>(
    parent: &gtk::Box,
    title: &str,
    on_confirm: F,
) {
    let window = parent.root().and_downcast::<gtk::Window>();
    let mut builder = gtk::Window::builder()
        .title("Delete Playlist")
        .modal(true)
        .default_width(360)
        .css_classes(["account-card"]);
    if let Some(ref win) = window {
        builder = builder.transient_for(win);
    }
    let dialog = builder.build();

    let vbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(14)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();

    let lbl = gtk::Label::builder()
        .label(&format!(
            "Delete '{}' from your SoundCloud account? This also removes it on web and mobile.",
            title
        ))
        .wrap(true)
        .xalign(0.0)
        .css_classes(["track-card-title"])
        .build();

    let btn_row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::End)
        .build();

    let btn_cancel = gtk::Button::builder()
        .label("Cancel")
        .css_classes(["filter-chip"])
        .build();

    let btn_del = gtk::Button::builder()
        .label("Delete")
        .css_classes(["filter-chip", "active"])
        .build();

    let d1 = dialog.clone();
    btn_cancel.connect_clicked(move |_| d1.close());

    let d2 = dialog.clone();
    btn_del.connect_clicked(move |_| {
        on_confirm();
        d2.close();
    });

    btn_row.append(&btn_cancel);
    btn_row.append(&btn_del);
    vbox.append(&lbl);
    vbox.append(&btn_row);
    dialog.set_child(Some(&vbox));
    dialog.present();
}

pub fn show_add_to_playlist_dialog<FAdd, FCreate>(
    parent: &impl IsA<gtk::Window>,
    track: &Track,
    initial_owned_playlists: Vec<Playlist>,
    is_authenticated: bool,
    is_loading_initial: bool,
    on_add: FAdd,
    on_create_and_add: FCreate,
) -> Rc<dyn Fn(Vec<Playlist>)>
where
    FAdd: Fn(u64, String) + 'static,
    FCreate: Fn(CreatePlaylistPayload) + 'static,
{
    let dialog = gtk::Window::builder()
        .title("Add to Playlist")
        .modal(true)
        .transient_for(parent)
        .default_width(430)
        .default_height(400)
        .css_classes(["account-card"])
        .build();

    let vbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();

    let hdr = gtk::Label::builder()
        .label(&format!("Add \"{}\"", track.title))
        .css_classes(["track-card-title"])
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    vbox.append(&hdr);

    if !is_authenticated {
        let msg = gtk::Label::builder()
            .label("Sign in via Settings to add tracks to your SoundCloud playlists.")
            .css_classes(["player-artist"])
            .wrap(true)
            .xalign(0.0)
            .margin_top(12)
            .build();
        let btn_close = gtk::Button::builder()
            .label("Close")
            .css_classes(["filter-chip", "active"])
            .halign(gtk::Align::End)
            .build();
        let dc = dialog.clone();
        btn_close.connect_clicked(move |_| dc.close());
        vbox.append(&msg);
        vbox.append(&btn_close);
        dialog.set_child(Some(&vbox));
        dialog.present();
        return Rc::new(|_| {});
    }

    let on_add_rc = Rc::new(on_add);
    let on_create_rc = Rc::new(on_create_and_add);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .hexpand(true)
        .vexpand(true)
        .build();

    let list_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();

    let populate_list = {
        let list_box_c = list_box.clone();
        let on_add_c = Rc::clone(&on_add_rc);
        let dialog_weak = dialog.downgrade();
        Rc::new(move |playlists: Vec<Playlist>, loading: bool| {
            let Some(dlg) = dialog_weak.upgrade() else {
                return;
            };
            while let Some(child) = list_box_c.first_child() {
                list_box_c.remove(&child);
            }
            if playlists.is_empty() {
                let text = if loading {
                    "Loading your playlists from SoundCloud..."
                } else {
                    "No owned playlists found yet. Create a new playlist below to add this track."
                };
                let empty = gtk::Label::builder()
                    .label(text)
                    .css_classes(["player-artist"])
                    .wrap(true)
                    .xalign(0.0)
                    .margin_top(8)
                    .build();
                list_box_c.append(&empty);
                return;
            }
            for pl in playlists {
                let row_box = gtk::Box::builder()
                    .orientation(gtk::Orientation::Horizontal)
                    .spacing(10)
                    .margin_start(6)
                    .margin_end(6)
                    .margin_top(4)
                    .margin_bottom(4)
                    .build();

                let icon = gtk::Image::builder()
                    .icon_name("media-playlist-consecutive-symbolic")
                    .pixel_size(18)
                    .build();

                let title_lbl = gtk::Label::builder()
                    .label(&pl.title)
                    .css_classes(["track-card-title"])
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build();

                let count = pl.track_count.unwrap_or(pl.tracks.len() as u64);
                let vis = if pl.is_public == Some(false) {
                    "Private • "
                } else {
                    ""
                };
                let meta = gtk::Label::builder()
                    .label(&format!("{}{} tracks", vis, count))
                    .css_classes(["time-label"])
                    .build();

                row_box.append(&icon);
                row_box.append(&title_lbl);
                row_box.append(&meta);

                let btn = gtk::Button::builder()
                    .child(&row_box)
                    .css_classes(["track-card"])
                    .build();

                let pl_id = pl.id;
                let pl_title = pl.title.clone();
                let add_cb = Rc::clone(&on_add_c);
                let d_c = dlg.clone();
                btn.connect_clicked(move |_| {
                    add_cb(pl_id, pl_title.clone());
                    d_c.close();
                });
                list_box_c.append(&btn);
            }
        })
    };

    populate_list(initial_owned_playlists, is_loading_initial);

    scroller.set_child(Some(&list_box));
    vbox.append(&scroller);

    let sep = gtk::Separator::builder()
        .orientation(gtk::Orientation::Horizontal)
        .build();
    vbox.append(&sep);

    let new_lbl = gtk::Label::builder()
        .label("Or create a new playlist with this track:")
        .css_classes(["track-card-artist"])
        .halign(gtk::Align::Start)
        .build();
    vbox.append(&new_lbl);

    let new_row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .build();

    let title_entry = gtk::Entry::builder()
        .placeholder_text("New playlist title...")
        .css_classes(["sc-search-entry"])
        .hexpand(true)
        .build();

    let check_priv = gtk::CheckButton::builder()
        .label("Private")
        .active(false)
        .build();

    let btn_create = gtk::Button::builder()
        .label("Create & Add")
        .css_classes(["filter-chip", "active"])
        .build();

    let track_id = track.id;
    let submit_create = {
        let d_create = dialog.clone();
        let t_ent = title_entry.clone();
        let priv_c = check_priv.clone();
        let create_cb = Rc::clone(&on_create_rc);
        move || {
            let title = t_ent.text().trim().to_string();
            if !title.is_empty() {
                let payload = CreatePlaylistPayload {
                    title,
                    description: None,
                    sharing: if priv_c.is_active() {
                        "private".to_string()
                    } else {
                        "public".to_string()
                    },
                    tracks: vec![track_id],
                };
                create_cb(payload);
                d_create.close();
            }
        }
    };

    let sub1 = submit_create.clone();
    btn_create.connect_clicked(move |_| sub1());
    title_entry.connect_activate(move |_| submit_create());

    new_row.append(&title_entry);
    new_row.append(&check_priv);
    new_row.append(&btn_create);
    vbox.append(&new_row);

    dialog.set_child(Some(&vbox));
    dialog.present();

    let updater_fn = Rc::clone(&populate_list);
    Rc::new(move |fresh_playlists: Vec<Playlist>| {
        updater_fn(fresh_playlists, false);
    })
}
