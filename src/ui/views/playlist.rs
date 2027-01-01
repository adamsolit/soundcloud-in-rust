use crate::ui::Callback;
use crate::ui::context_menu::QueuePlace;
use crate::ui::icons::{self, Icon};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

use crate::models::playlist::{CreatePlaylistPayload, Playlist};
use crate::models::track::Track;
use crate::ui::artist_link;
use crate::ui::cover_card;
use crate::ui::list_filter::ListFilter;
use crate::ui::status;
use crate::ui::track_row::{self, TrackRowHandlers, TrackRowOptions, TrailingAction};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistDownload {
    Available,
    Running { done: usize, total: usize },
    Complete,
}

pub struct PlaylistView {
    on_closed: Callback<dyn Fn()>,
    container: gtk::Box,
    view_stack: gtk::Stack,
    playlists_flow: gtk::Box,
    // Detail view widgets
    detail_page: gtk::ScrolledWindow,
    detail_artwork: gtk::Image,
    detail_title: gtk::Label,
    detail_author: gtk::Label,
    detail_meta: gtk::Label,
    detail_tracks_flow: gtk::Box,
    detail_spinner: gtk::Spinner,
    btn_download: gtk::Button,
    btn_shuffle: gtk::ToggleButton,
    btn_unlike_playlist: gtk::Button,
    current_detail_playlist: Rc<RefCell<Option<Playlist>>>,
    is_authenticated: Rc<std::cell::Cell<bool>>,
    current_user_id: Rc<std::cell::Cell<Option<u64>>>,
    // Callbacks
    on_play_track: Callback<dyn Fn(Track)>,
    on_play_queue: Callback<dyn Fn(Vec<Track>, usize)>,
    on_like_track: Callback<dyn Fn(Track, bool)>,
    on_unlike_playlist: Callback<dyn Fn(u64, bool)>,
    on_select_playlist: Callback<dyn Fn(u64)>,
    on_create_playlist: Callback<dyn Fn(CreatePlaylistPayload)>,
    on_queue_track: Callback<dyn Fn(Track, QueuePlace)>,
    on_add_to_playlist: Callback<dyn Fn(Track)>,
    on_remove_track: Callback<dyn Fn(u64, u64)>,
    on_refresh_detail: Callback<dyn Fn(u64)>,
    on_select_track: Callback<dyn Fn(Track)>,
    on_artist_click: Callback<dyn Fn(u64)>,
    on_stash_track: Callback<dyn Fn(Track)>,
    is_stashed_fn: Callback<dyn Fn(u64) -> bool>,
    on_reorder: Callback<dyn Fn(u64, Vec<u64>)>,
    on_download: Callback<dyn Fn(Playlist)>,
    on_cover: Callback<dyn Fn(String)>,
    filter: ListFilter,
    /// Tracks on screen, in the order they are shown and played; shared by all rows.
    detail_tracks: track_row::SharedTracks,
    this: RefCell<std::rc::Weak<Self>>,
    /// Fingerprint of the playlist cards on screen; see `set_playlists`.
    rendered_key: RefCell<String>,
}

impl Default for PlaylistView {
    fn default() -> Self {
        Self::new()
    }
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
            .halign(gtk::Align::End)
            .margin_end(14)
            .build();

        let btn_new_playlist =
            crate::ui::icon_label_button(Icon::Add, false, "New Playlist", &["filter-chip"]);

        list_header.append(&btn_new_playlist);
        list_page.append(&list_header);

        let scrolled_list = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .build();
        crate::ui::smooth_scroll::attach(&scrolled_list);

        let playlists_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .margin_end(14)
            .hexpand(true)
            .build();

        scrolled_list.set_child(Some(&playlists_flow));
        list_page.append(&scrolled_list);

        // ==========================================
        // PAGE 2: PLAYLIST DETAIL VIEW
        // ==========================================
        // The header scrolls away with the tracks, so a long playlist gets the full height.
        let detail_page = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .build();
        crate::ui::smooth_scroll::attach(&detail_page);

        let detail_content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .margin_end(14)
            .hexpand(true)
            .build();
        detail_page.set_child(Some(&detail_content));

        // Top navigation bar: "← Back to Playlists"
        let detail_nav_bar = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();

        let btn_back =
            crate::ui::icon_label_button(Icon::Back, false, "All playlists", &["filter-chip"]);

        let detail_spinner = gtk::Spinner::builder()
            .spinning(false)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .halign(gtk::Align::Start)
            .build();

        let btn_refresh_detail = gtk::Button::builder()
            .css_classes(["btn-transport"])
            .tooltip_text("Refresh tracks from SoundCloud")
            .valign(gtk::Align::Center)
            .build();
        icons::set_on_button(&btn_refresh_detail, Icon::Refresh, false);

        detail_nav_bar.append(&btn_back);
        detail_nav_bar.append(&detail_spinner);
        detail_nav_bar.append(&btn_refresh_detail);
        detail_content.append(&detail_nav_bar);

        // Playlist Hero Card
        let hero_card = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(18)
            .css_classes(["account-card"])
            .build();

        let detail_artwork = gtk::Image::builder()
            .pixel_size(110)
            .paintable(&icons::paintable(Icon::Playlist, false))
            .css_classes(["player-artwork", "artwork-placeholder"])
            .valign(gtk::Align::Center)
            .build();

        let hero_meta = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();

        let detail_title = gtk::Label::builder()
            .label("Playlist Title")
            .css_classes(["hero-title"])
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
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let detail_meta = gtk::Label::builder()
            .label("0 tracks")
            .css_classes(["time-label"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let current_detail_playlist: Rc<RefCell<Option<Playlist>>> = Rc::new(RefCell::new(None));
        let is_authenticated = Rc::new(std::cell::Cell::new(false));
        let current_user_id: Rc<std::cell::Cell<Option<u64>>> = Rc::new(std::cell::Cell::new(None));
        let on_play_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_play_queue: Callback<dyn Fn(Vec<Track>, usize)> = Rc::new(RefCell::new(None));
        let on_like_track: Callback<dyn Fn(Track, bool)> = Rc::new(RefCell::new(None));
        let on_unlike_playlist: Callback<dyn Fn(u64, bool)> = Rc::new(RefCell::new(None));
        let on_select_playlist: Callback<dyn Fn(u64)> = Rc::new(RefCell::new(None));
        let on_create_playlist: Callback<dyn Fn(CreatePlaylistPayload)> =
            Rc::new(RefCell::new(None));
        let on_queue_track: Callback<dyn Fn(Track, QueuePlace)> = Rc::new(RefCell::new(None));
        let on_add_to_playlist: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_remove_track: Callback<dyn Fn(u64, u64)> = Rc::new(RefCell::new(None));
        let on_refresh_detail: Callback<dyn Fn(u64)> = Rc::new(RefCell::new(None));
        let on_select_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_artist_click: Callback<dyn Fn(u64)> = Rc::new(RefCell::new(None));
        let on_stash_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let is_stashed_fn: Callback<dyn Fn(u64) -> bool> = Rc::new(RefCell::new(None));

        let owner = Rc::clone(&current_detail_playlist);
        artist_link::attach_dynamic(&detail_author, move || {
            owner.borrow().as_ref().and_then(Playlist::owner_id)
        });

        let ref_det_cb = Rc::clone(&on_refresh_detail);
        let ref_det_pl = Rc::clone(&current_detail_playlist);
        btn_refresh_detail.connect_clicked(move |_| {
            let pl_id_opt = ref_det_pl.borrow().as_ref().map(|p| p.id);
            if let Some(pl_id) = pl_id_opt
                && let Some(ref cb) = *ref_det_cb.borrow()
            {
                cb(pl_id);
            }
        });

        let play_actions_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .build();

        let btn_shuffle = gtk::ToggleButton::builder()
            .css_classes(["filter-chip"])
            .tooltip_text("Shuffle: OFF (sequential playback order)")
            .build();

        icons::set_on_button(btn_shuffle.upcast_ref(), Icon::Shuffle, false);
        btn_shuffle.connect_toggled(|btn| {
            if btn.is_active() {
                btn.add_css_class("active");
                btn.set_tooltip_text(Some("Shuffle: ON (random playback order)"));
            } else {
                btn.remove_css_class("active");
                btn.set_tooltip_text(Some("Shuffle: OFF (sequential playback order)"));
            }
        });

        let btn_play_all =
            crate::ui::icon_label_button(Icon::Play, true, "Play All", &["btn-pill-play"]);

        let detail_tracks: track_row::SharedTracks = Rc::default();
        let shown_tracks = Rc::clone(&detail_tracks);
        let play_q_cb = Rc::clone(&on_play_queue);
        let btn_shuffle_c = btn_shuffle.clone();
        btn_play_all.connect_clicked(move |_| {
            // What is on screen: a filtered or sorted playlist plays that way too
            let tracks = shown_tracks.borrow().clone();
            if !tracks.is_empty()
                && let Some(ref cb) = *play_q_cb.borrow()
            {
                let is_shuffle = btn_shuffle_c.is_active();
                let start_idx = if is_shuffle && tracks.len() > 1 {
                    fastrand::usize(..tracks.len())
                } else {
                    0
                };
                cb(tracks, start_idx);
            }
        });

        let btn_unlike_playlist =
            crate::ui::icon_label_button(Icon::Star, true, "Unlike", &["filter-chip"]);

        let cur_pl_unlike = Rc::clone(&current_detail_playlist);
        let cur_uid_unlike = Rc::clone(&current_user_id);
        let unlike_cb = Rc::clone(&on_unlike_playlist);
        let vs_clone2 = view_stack.clone();
        let on_closed: Callback<dyn Fn()> = Rc::new(RefCell::new(None));
        let closed_cb = Rc::clone(&on_closed);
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
                    let closed = Rc::clone(&closed_cb);
                    show_confirm_delete_playlist_dialog(&cont_del, &title, move || {
                        if let Some(ref cb) = *cb_c.borrow() {
                            cb(id, true);
                        }
                        vs_c.set_visible_child_name("list");
                        if let Some(ref cb) = *closed.borrow() {
                            cb();
                        }
                    });
                } else {
                    if let Some(ref cb) = *unlike_cb.borrow() {
                        cb(id, false);
                    }
                    vs_clone2.set_visible_child_name("list");
                    if let Some(ref cb) = *closed_cb.borrow() {
                        cb();
                    }
                }
            }
        });

        let btn_download =
            crate::ui::icon_label_button(Icon::Download, false, "Download", &["filter-chip"]);
        let on_download: Callback<dyn Fn(Playlist)> = Rc::new(RefCell::new(None));
        {
            let (playlist, download) =
                (Rc::clone(&current_detail_playlist), Rc::clone(&on_download));
            btn_download.connect_clicked(move |_| {
                let playlist = playlist.borrow().clone();
                if let (Some(playlist), Some(cb)) = (playlist, &*download.borrow()) {
                    cb(playlist);
                }
            });
        }

        play_actions_row.append(&btn_play_all);
        play_actions_row.append(&btn_shuffle);
        play_actions_row.append(&btn_download);
        play_actions_row.append(&btn_unlike_playlist);

        hero_meta.append(&detail_title);
        hero_meta.append(&detail_author);
        hero_meta.append(&detail_meta);
        hero_meta.append(&play_actions_row);

        let btn_cover = gtk::Button::builder()
            .child(&detail_artwork)
            .css_classes(["cover-open"])
            .tooltip_text("Show cover")
            .valign(gtk::Align::Center)
            .build();
        let on_cover: Callback<dyn Fn(String)> = Rc::new(RefCell::new(None));
        {
            let (playlist, show) = (Rc::clone(&current_detail_playlist), Rc::clone(&on_cover));
            btn_cover.connect_clicked(move |_| {
                let cover = playlist
                    .borrow()
                    .as_ref()
                    .and_then(Playlist::large_cover_url);
                if let (Some(url), Some(cb)) = (cover, &*show.borrow()) {
                    cb(url);
                }
            });
        }
        hero_card.append(&btn_cover);
        hero_card.append(&hero_meta);
        detail_content.append(&hero_card);

        let detail_tracks_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();

        let filter = ListFilter::new("Playlist order", "Reverse order");
        detail_content.append(filter.widget());
        detail_content.append(&detail_tracks_flow);

        view_stack.add_named(&list_page, Some("list"));
        view_stack.add_named(&detail_page, Some("detail"));
        view_stack.set_visible_child_name("list");
        container.append(&view_stack);

        // Connect Back button
        let vs_clone = view_stack.clone();
        let back_cb = Rc::clone(&on_closed);
        btn_back.connect_clicked(move |_| {
            vs_clone.set_visible_child_name("list");
            if let Some(ref cb) = *back_cb.borrow() {
                cb();
            }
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
            on_closed,
            playlists_flow,
            detail_page,
            detail_artwork,
            detail_title,
            detail_author,
            detail_meta,
            detail_tracks_flow,
            detail_spinner,
            btn_download,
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
            on_refresh_detail,
            on_select_track,
            on_artist_click,
            on_stash_track,
            is_stashed_fn,
            on_reorder: Rc::new(RefCell::new(None)),
            on_download,
            on_cover,
            filter,
            detail_tracks,
            this: Default::default(),
            rendered_key: RefCell::new(String::new()),
        }
    }

    /// Redraws the tracks when the filter changes. Needs the shared handle, so it is separate from
    /// `new`.
    pub fn enable_filter(self: &Rc<Self>) {
        let view = Rc::downgrade(self);
        self.filter.connect_changed(move || {
            if let Some(view) = view.upgrade() {
                view.render_tracks();
            }
        });
        // Dragging a row needs the handle as well
        *self.this.borrow_mut() = Rc::downgrade(self);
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

    /// Makes the next `set_playlists` rebuild the list, e.g. to restore a card hidden by a failed
    /// delete.
    pub fn invalidate_list(&self) {
        self.rendered_key.borrow_mut().clear();
    }

    /// Called when a playlist is opened or closed.
    pub fn connect_page_changed<F: Fn() + 'static>(&self, f: F) {
        self.view_stack
            .connect_visible_child_name_notify(move |_| f());
    }

    /// Called when the user leaves the open playlist with its own buttons.
    pub fn connect_closed(&self, f: impl Fn() + 'static) {
        *self.on_closed.borrow_mut() = Some(Box::new(f));
    }

    /// Goes back to all playlists. The closed one stays loaded for `reopen_detail`.
    pub fn close_detail(&self) {
        self.set_loading(false);
        self.view_stack.set_visible_child_name("list");
    }

    /// Shows a playlist again that is still loaded. Returns `false` if it isn't.
    pub fn reopen_detail(&self, playlist_id: u64) -> bool {
        let loaded = self.current_detail_playlist_id() == Some(playlist_id);
        if loaded {
            self.view_stack.set_visible_child_name("detail");
        }
        loaded
    }

    /// Whether this playlist is the page on screen.
    pub fn shows(&self, playlist_id: u64) -> bool {
        self.is_detail_visible() && self.current_detail_playlist_id() == Some(playlist_id)
    }

    pub fn is_detail_visible(&self) -> bool {
        self.view_stack.visible_child_name().as_deref() == Some("detail")
    }

    pub fn current_detail_playlist_id(&self) -> Option<u64> {
        self.current_detail_playlist.borrow().as_ref().map(|p| p.id)
    }

    pub fn set_playlists(&self, playlists: Vec<Playlist>) {
        // Unchanged lists keep their rows and scroll position
        let key = format!(
            "{}|{:?}|{:?}",
            self.is_authenticated.get(),
            self.current_user_id.get(),
            playlists
                .iter()
                .map(|p| (p.id, &p.title, p.track_count, &p.artwork_url))
                .collect::<Vec<_>>()
        );
        if self.rendered_key.replace(key.clone()) == key {
            return;
        }
        status::clear(&self.playlists_flow);

        if playlists.is_empty() {
            let body = if self.is_authenticated.get() {
                "Create one with New Playlist."
            } else {
                "Sign in from Settings to sync your playlists."
            };
            self.playlists_flow
                .append(&status::message(Icon::Playlist, "No playlists yet", body));
            return;
        }

        let grid = cover_card::grid();
        for playlist in &playlists {
            cover_card::append(&grid, &self.create_playlist_card(playlist));
        }
        self.playlists_flow.append(&grid);
    }

    fn create_playlist_card(&self, playlist: &Playlist) -> gtk::Box {
        let id = playlist.id;
        let is_owned =
            playlist.owner_id().is_some() && playlist.owner_id() == self.current_user_id.get();
        let count = playlist.track_count.unwrap_or(playlist.tracks.len() as u64);
        let subtitle = if is_owned {
            format!("{count} tracks")
        } else {
            format!("{count} tracks by {}", playlist.author_name())
        };

        let select = Rc::clone(&self.on_select_playlist);
        let open = move || {
            if let Some(ref cb) = *select.borrow() {
                cb(id);
            }
        };

        let title = playlist.title.clone();
        let container = self.container.downgrade();
        let unlike = Rc::clone(&self.on_unlike_playlist);
        let remove = move |card: &gtk::Box| {
            let run = {
                let unlike = Rc::clone(&unlike);
                let card = card.downgrade();
                move || {
                    if let Some(cell) = card.upgrade().and_then(|c| c.parent()) {
                        cell.set_visible(false);
                    }
                    if let Some(ref cb) = *unlike.borrow() {
                        cb(id, is_owned);
                    }
                }
            };
            if !is_owned {
                run();
            } else if let Some(container) = container.upgrade() {
                show_confirm_delete_playlist_dialog(&container, &title, run);
            }
        };
        let (icon, tooltip) = if is_owned {
            (Icon::Trash, "Delete playlist from SoundCloud")
        } else {
            (Icon::Star, "Unlike and remove playlist")
        };

        cover_card::link(
            playlist
                .cover_url()
                .map(|url| url.replace("-large.", "-t300x300."))
                .as_deref(),
            &playlist.title,
            &subtitle,
            open,
            Some(TrailingAction {
                icon,
                filled: !is_owned,
                tooltip,
                on_click: Box::new(remove),
            }),
        )
    }

    /// Switches to the detail page with placeholders. Refreshing the open playlist keeps its rows.
    pub fn begin_detail_loading(&self, playlist_id: u64) {
        self.set_loading(true);
        if self.is_detail_visible() && self.current_detail_playlist_id() == Some(playlist_id) {
            return;
        }
        self.detail_page.vadjustment().set_value(0.0);
        *self.current_detail_playlist.borrow_mut() = None;
        self.detail_tracks.borrow_mut().clear();
        self.filter.set_visible(false);
        self.detail_title.set_label("Loading…");
        self.detail_author.set_label("");
        artist_link::set_active(&self.detail_author, false);
        self.detail_meta.set_label("");
        crate::ui::image_loader::load_into_image(&self.detail_artwork, None, Icon::Playlist);
        status::clear(&self.detail_tracks_flow);
        self.detail_tracks_flow.append(&status::skeleton_rows(7));
        self.view_stack.set_visible_child_name("detail");
    }

    /// Leaves the detail page if it never received a playlist.
    pub fn cancel_detail_loading(&self) {
        if self.current_detail_playlist_id().is_none() {
            self.view_stack.set_visible_child_name("list");
        }
    }

    /// Sets and opens the playlist detail view with all tracks
    pub fn open_playlist_detail(&self, playlist: Playlist) {
        let is_owned =
            playlist.owner_id().is_some() && playlist.owner_id() == self.current_user_id.get();
        let playlist_id = playlist.id;
        let previous = self.current_detail_playlist.replace(Some(playlist.clone()));
        if previous.is_none_or(|p| p.id != playlist_id) {
            self.detail_page.vadjustment().set_value(0.0);
            self.filter.reset();
        }

        self.detail_title.set_label(&playlist.title);
        self.detail_author
            .set_label(&format!("By {}", playlist.author_name()));
        artist_link::set_active(&self.detail_author, playlist.owner_id().is_some());

        let count = playlist.track_count.unwrap_or(playlist.tracks.len() as u64);
        let visibility = if playlist.is_public == Some(false) {
            "Private Playlist"
        } else {
            "Playlist"
        };
        self.detail_meta
            .set_label(&format!("{} • {} tracks", visibility, count));

        if is_owned {
            crate::ui::set_icon_label(&self.btn_unlike_playlist, Icon::Trash, false, "Delete");
            self.btn_unlike_playlist
                .set_tooltip_text(Some("Permanently delete this playlist from SoundCloud"));
        } else {
            crate::ui::set_icon_label(&self.btn_unlike_playlist, Icon::Star, true, "Unlike");
            self.btn_unlike_playlist
                .set_tooltip_text(Some("Unlike and remove this playlist from your library"));
        }

        let cover_url = playlist.cover_url();
        crate::ui::image_loader::load_into_image(
            &self.detail_artwork,
            cover_url.as_deref(),
            Icon::Playlist,
        );

        self.filter.set_visible(!playlist.tracks.is_empty());
        self.render_tracks();
        self.view_stack.set_visible_child_name("detail");
    }

    fn is_owned(&self, playlist: &Playlist) -> bool {
        playlist.owner_id().is_some() && playlist.owner_id() == self.current_user_id.get()
    }

    fn render_tracks(&self) {
        let open = self.current_detail_playlist.borrow();
        let Some(ref playlist) = *open else { return };
        let playlist_id = playlist.id;
        let is_owned = self.is_owned(playlist);
        let shown = self.filter.arrange(&playlist.tracks);
        *self.detail_tracks.borrow_mut() =
            shown.iter().map(|&i| playlist.tracks[i].clone()).collect();
        status::clear(&self.detail_tracks_flow);

        if playlist.tracks.is_empty() {
            self.detail_tracks_flow.append(&status::message(
                Icon::Playlist,
                "This playlist is empty",
                "Right-click any track and choose Add to Playlist.",
            ));
            return;
        }
        if shown.is_empty() {
            self.detail_tracks_flow.append(&status::message(
                Icon::Search,
                "No matches",
                "Nothing in this playlist has that in its title or artist.",
            ));
            return;
        }

        // Only a complete list in its own order can be rearranged
        let movable = is_owned && self.filter.is_neutral();
        let handlers = self.row_handlers();
        for (index, &original) in shown.iter().enumerate() {
            let track = &playlist.tracks[original];
            let track_id = track.id;
            let remove = Rc::clone(&self.on_remove_track);
            let options = TrackRowOptions {
                liked: track.user_favorite.unwrap_or(false),
                number: Some(original + 1),
                trailing: is_owned.then(|| TrailingAction {
                    icon: Icon::Remove,
                    filled: false,
                    tooltip: "Remove from playlist",
                    on_click: Box::new(move |row: &gtk::Box| {
                        row.set_visible(false);
                        if let Some(ref cb) = *remove.borrow() {
                            cb(playlist_id, track_id);
                        }
                    }),
                }),
                ..Default::default()
            };
            let row = track_row::build(&self.detail_tracks, index, track, &handlers, options);
            if movable {
                let view = self.this.borrow().clone();
                crate::ui::reorder::attach(
                    &row,
                    index,
                    Rc::new(move |from, to| {
                        if let Some(view) = view.upgrade() {
                            view.move_track(playlist_id, from, to);
                        }
                    }),
                );
            }
            self.detail_tracks_flow.append(&row);
        }
    }

    fn move_track(&self, playlist_id: u64, from: usize, to: usize) {
        let ids: Vec<u64> = {
            let mut open = self.current_detail_playlist.borrow_mut();
            let Some(playlist) = open.as_mut().filter(|p| p.id == playlist_id) else {
                return;
            };
            if from >= playlist.tracks.len() || to >= playlist.tracks.len() {
                return;
            }
            let track = playlist.tracks.remove(from);
            playlist.tracks.insert(to, track);
            playlist.tracks.iter().map(|t| t.id).collect()
        };
        self.render_tracks();
        if let Some(ref cb) = *self.on_reorder.borrow() {
            cb(playlist_id, ids);
        }
    }

    /// Shows how far the download of the open playlist is.
    pub fn show_download(&self, state: PlaylistDownload) {
        let (icon, label, tooltip) = match state {
            PlaylistDownload::Available => (
                Icon::Download,
                "Download".to_string(),
                "Save every track for listening offline",
            ),
            PlaylistDownload::Running { done, total } => (
                Icon::Close,
                format!("Downloading {done}/{total}"),
                "Click to stop",
            ),
            PlaylistDownload::Complete => (
                Icon::Check,
                "Downloaded".to_string(),
                "Every track is available offline",
            ),
        };
        crate::ui::set_icon_label(&self.btn_download, icon, false, &label);
        self.btn_download.set_tooltip_text(Some(tooltip));
        self.btn_download
            .set_sensitive(state != PlaylistDownload::Complete);
    }

    pub fn current_detail_tracks(&self) -> Vec<u64> {
        let open = self.current_detail_playlist.borrow();
        open.as_ref()
            .map(|p| p.tracks.iter().map(|t| t.id).collect())
            .unwrap_or_default()
    }

    pub fn connect_reorder<F: Fn(u64, Vec<u64>) + 'static>(&self, f: F) {
        *self.on_reorder.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_download<F: Fn(Playlist) + 'static>(&self, f: F) {
        *self.on_download.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_cover_clicked<F: Fn(String) + 'static>(&self, f: F) {
        *self.on_cover.borrow_mut() = Some(Box::new(f));
    }

    fn row_handlers(&self) -> TrackRowHandlers {
        TrackRowHandlers {
            play_queue: Rc::clone(&self.on_play_queue),
            like: Rc::clone(&self.on_like_track),
            add_to_playlist: Rc::clone(&self.on_add_to_playlist),
            queue: Rc::clone(&self.on_queue_track),
            select: Rc::clone(&self.on_select_track),
            artist: Some(Rc::clone(&self.on_artist_click)),
            stash: Rc::clone(&self.on_stash_track),
            is_stashed: Rc::clone(&self.is_stashed_fn),
        }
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

    pub fn connect_refresh_detail<F: Fn(u64) + 'static>(&self, f: F) {
        *self.on_refresh_detail.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_select_playlist<F: Fn(u64) + 'static>(&self, f: F) {
        *self.on_select_playlist.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_create_playlist<F: Fn(CreatePlaylistPayload) + 'static>(&self, f: F) {
        *self.on_create_playlist.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_queue_track<F: Fn(Track, QueuePlace) + 'static>(&self, f: F) {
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
    on_create: Callback<dyn Fn(CreatePlaylistPayload)>,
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
    crate::ui::play_key::attach(&dialog);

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
    crate::ui::play_key::attach(&dialog);

    let vbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(14)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();

    let lbl = gtk::Label::builder()
        .label(format!(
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
    crate::ui::play_key::attach(&dialog);

    let vbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();

    let hdr = gtk::Label::builder()
        .label(format!("Add \"{}\"", track.title))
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
    crate::ui::smooth_scroll::attach(&scroller);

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
                    .paintable(&icons::paintable(Icon::Playlist, false))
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
                    .label(format!("{}{} tracks", vis, count))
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
