use crate::ui::Callback;
use crate::ui::context_menu::QueuePlace;
use crate::ui::icons::{self, Icon};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::models::playlist::Playlist;
use crate::models::track::Track;
use crate::ui::list_filter::ListFilter;
use crate::ui::status;
use crate::ui::track_row::{self, TrackRowHandlers, TrackRowOptions, TrailingAction};
use crate::ui::views::playlist::PlaylistView;

/// Of a row in Likes whose track was just unliked.
const UNLIKED_OPACITY: f64 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryTab {
    Likes,
    Playlists,
    History,
    Stash,
}

pub struct LibraryView {
    container: gtk::Box,
    stack: gtk::Stack,
    tracks_flow: gtk::Box,
    sync_spinner: gtk::Spinner,
    pub playlist_view: Rc<PlaylistView>,
    tab_likes_btn: gtk::Button,
    tab_playlists_btn: gtk::Button,
    tab_history_btn: gtk::Button,
    tab_stash_btn: gtk::Button,
    current_tab: Rc<RefCell<LibraryTab>>,
    is_authenticated: Rc<std::cell::Cell<bool>>,
    on_play_track: Callback<dyn Fn(Track)>,
    on_play_queue: Callback<dyn Fn(Vec<Track>, usize)>,
    on_like_track: Callback<dyn Fn(Track, bool)>,
    on_tab_change: Callback<dyn Fn(LibraryTab)>,
    on_refresh: Callback<dyn Fn(LibraryTab)>,
    on_queue_track: Callback<dyn Fn(Track, QueuePlace)>,
    on_add_to_playlist: Callback<dyn Fn(Track)>,
    on_select_track: Callback<dyn Fn(Track)>,
    on_artist_click: Callback<dyn Fn(u64)>,
    on_remove_stash: Callback<dyn Fn(u64)>,
    on_stash_track: Callback<dyn Fn(Track)>,
    is_stashed_fn: Callback<dyn Fn(u64) -> bool>,
    /// The tracks on screen, in the order they are shown and played.
    current_tracks: Rc<RefCell<Vec<Track>>>,
    filter: ListFilter,
    /// Everything in the open tab, before filtering.
    all_tracks: RefCell<Vec<Track>>,
    /// File sizes by track, while the open tab is Downloads.
    download_sizes: RefCell<HashMap<u64, u64>>,
    /// Likes removed since the list was loaded. They stay visible, dimmed.
    unliked: Rc<RefCell<HashSet<u64>>>,
    shown_tab: Cell<Option<LibraryTab>>,
    /// Fingerprint of the rows on screen; see `set_tracks`.
    rendered_key: RefCell<String>,
}

impl Default for LibraryView {
    fn default() -> Self {
        Self::new()
    }
}

impl LibraryView {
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

        // 1. Header & Tab Switcher
        let sync_spinner = gtk::Spinner::builder()
            .spinning(false)
            .halign(gtk::Align::End)
            .hexpand(true)
            .build();

        let btn_refresh = gtk::Button::builder()
            .css_classes(["btn-transport"])
            .tooltip_text("Sync Likes & Playlists with SoundCloud")
            .valign(gtk::Align::Center)
            .build();
        icons::set_on_button(&btn_refresh, Icon::Refresh, false);

        // Tab buttons: Liked Tracks | Playlists | Listening History
        let tabs_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .margin_end(14)
            .build();

        let tab_likes_btn = gtk::Button::builder()
            .label("Likes")
            .css_classes(["filter-chip", "active"])
            .build();

        let tab_playlists_btn = gtk::Button::builder()
            .label("Playlists")
            .css_classes(["filter-chip"])
            .build();

        let tab_history_btn = gtk::Button::builder()
            .label("History")
            .css_classes(["filter-chip"])
            .build();

        let tab_stash_btn = gtk::Button::builder()
            .label("Downloads")
            .css_classes(["filter-chip"])
            .build();

        tabs_box.append(&tab_likes_btn);
        tabs_box.append(&tab_playlists_btn);
        tabs_box.append(&tab_history_btn);
        tabs_box.append(&tab_stash_btn);
        tabs_box.append(&sync_spinner);
        tabs_box.append(&btn_refresh);
        container.append(&tabs_box);

        // 2. Main Content Stack
        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(120)
            .hexpand(true)
            .vexpand(true)
            .build();

        // Page A: Tracks list (Likes & History & Stash)
        let scrolled_tracks = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .build();
        crate::ui::smooth_scroll::attach(&scrolled_tracks);

        let tracks_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .margin_end(14)
            .hexpand(true)
            .build();

        scrolled_tracks.set_child(Some(&tracks_flow));
        let filter = ListFilter::new("Newest first", "Oldest first");
        filter.widget().set_margin_end(14);
        let tracks_page = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        tracks_page.append(filter.widget());
        tracks_page.append(&scrolled_tracks);
        stack.add_named(&tracks_page, Some("tracks"));

        // Page B: Playlists view (Full playlist manager and detail viewer)
        let playlist_view = Rc::new(PlaylistView::new());
        stack.add_named(playlist_view.widget(), Some("playlists"));

        stack.set_visible_child_name("tracks");
        container.append(&stack);

        // An open playlist has its own refresh button, and hides the list this one refreshes
        let update_refresh = {
            let (button, stack) = (btn_refresh.downgrade(), stack.downgrade());
            let playlists = Rc::downgrade(&playlist_view);
            move || {
                if let (Some(button), Some(stack), Some(playlists)) =
                    (button.upgrade(), stack.upgrade(), playlists.upgrade())
                {
                    let in_playlist = stack.visible_child_name().as_deref() == Some("playlists")
                        && playlists.is_detail_visible();
                    button.set_visible(!in_playlist);
                }
            }
        };
        playlist_view.connect_page_changed(update_refresh.clone());
        stack.connect_visible_child_name_notify(move |_| update_refresh());

        let current_tab = Rc::new(RefCell::new(LibraryTab::Likes));
        let is_authenticated = Rc::new(std::cell::Cell::new(false));
        let on_play_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_play_queue: Callback<dyn Fn(Vec<Track>, usize)> = Rc::new(RefCell::new(None));
        let on_like_track: Callback<dyn Fn(Track, bool)> = Rc::new(RefCell::new(None));
        let on_tab_change: Callback<dyn Fn(LibraryTab)> = Rc::new(RefCell::new(None));
        let on_refresh: Callback<dyn Fn(LibraryTab)> = Rc::new(RefCell::new(None));
        let on_queue_track: Callback<dyn Fn(Track, QueuePlace)> = Rc::new(RefCell::new(None));
        let on_add_to_playlist: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_select_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_artist_click: Callback<dyn Fn(u64)> = Rc::new(RefCell::new(None));
        let on_remove_stash: Callback<dyn Fn(u64)> = Rc::new(RefCell::new(None));
        let on_stash_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let is_stashed_fn: Callback<dyn Fn(u64) -> bool> = Rc::new(RefCell::new(None));
        let current_tracks = Rc::new(RefCell::new(Vec::new()));

        let refresh_tab_c = Rc::clone(&current_tab);
        let refresh_cb_c = Rc::clone(&on_refresh);
        btn_refresh.connect_clicked(move |_| {
            let tab = *refresh_tab_c.borrow();
            if let Some(ref cb) = *refresh_cb_c.borrow() {
                cb(tab);
            }
        });

        // Connect tab switching
        let stack_likes = stack.clone();
        let tab_c1 = Rc::clone(&current_tab);
        let tab_cb1 = Rc::clone(&on_tab_change);
        let b_l1 = tab_likes_btn.clone();
        let b_p1 = tab_playlists_btn.clone();
        let b_h1 = tab_history_btn.clone();
        let b_s1 = tab_stash_btn.clone();

        tab_likes_btn.connect_clicked(move |_| {
            b_l1.add_css_class("active");
            b_p1.remove_css_class("active");
            b_h1.remove_css_class("active");
            b_s1.remove_css_class("active");
            stack_likes.set_visible_child_name("tracks");
            *tab_c1.borrow_mut() = LibraryTab::Likes;
            if let Some(ref cb) = *tab_cb1.borrow() {
                cb(LibraryTab::Likes);
            }
        });

        let stack_pl = stack.clone();
        let tab_c2 = Rc::clone(&current_tab);
        let tab_cb2 = Rc::clone(&on_tab_change);
        let b_l2 = tab_likes_btn.clone();
        let b_p2 = tab_playlists_btn.clone();
        let b_h2 = tab_history_btn.clone();
        let b_s2 = tab_stash_btn.clone();

        tab_playlists_btn.connect_clicked(move |_| {
            b_p2.add_css_class("active");
            b_l2.remove_css_class("active");
            b_h2.remove_css_class("active");
            b_s2.remove_css_class("active");
            stack_pl.set_visible_child_name("playlists");
            *tab_c2.borrow_mut() = LibraryTab::Playlists;
            if let Some(ref cb) = *tab_cb2.borrow() {
                cb(LibraryTab::Playlists);
            }
        });

        let stack_hist = stack.clone();
        let tab_c3 = Rc::clone(&current_tab);
        let tab_cb3 = Rc::clone(&on_tab_change);
        let b_l3 = tab_likes_btn.clone();
        let b_p3 = tab_playlists_btn.clone();
        let b_h3 = tab_history_btn.clone();
        let b_s3 = tab_stash_btn.clone();

        tab_history_btn.connect_clicked(move |_| {
            b_h3.add_css_class("active");
            b_l3.remove_css_class("active");
            b_p3.remove_css_class("active");
            b_s3.remove_css_class("active");
            stack_hist.set_visible_child_name("tracks");
            *tab_c3.borrow_mut() = LibraryTab::History;
            if let Some(ref cb) = *tab_cb3.borrow() {
                cb(LibraryTab::History);
            }
        });

        let stack_stash = stack.clone();
        let tab_c4 = Rc::clone(&current_tab);
        let tab_cb4 = Rc::clone(&on_tab_change);
        let b_l4 = tab_likes_btn.clone();
        let b_p4 = tab_playlists_btn.clone();
        let b_h4 = tab_history_btn.clone();
        let b_s4 = tab_stash_btn.clone();

        tab_stash_btn.connect_clicked(move |_| {
            b_s4.add_css_class("active");
            b_l4.remove_css_class("active");
            b_p4.remove_css_class("active");
            b_h4.remove_css_class("active");
            stack_stash.set_visible_child_name("tracks");
            *tab_c4.borrow_mut() = LibraryTab::Stash;
            if let Some(ref cb) = *tab_cb4.borrow() {
                cb(LibraryTab::Stash);
            }
        });

        Self {
            container,
            stack,
            tracks_flow,
            sync_spinner,
            playlist_view,
            tab_likes_btn,
            tab_playlists_btn,
            tab_history_btn,
            tab_stash_btn,
            current_tab,
            is_authenticated,
            on_play_track,
            on_play_queue,
            on_like_track,
            on_tab_change,
            on_refresh,
            on_queue_track,
            on_add_to_playlist,
            on_select_track,
            on_artist_click,
            on_remove_stash,
            on_stash_track,
            is_stashed_fn,
            current_tracks,
            filter,
            all_tracks: Default::default(),
            download_sizes: Default::default(),
            unliked: Default::default(),
            shown_tab: Default::default(),
            rendered_key: RefCell::new(String::new()),
        }
    }

    /// Redraws the list when the filter changes. Needs the shared handle, so it is separate from
    /// `new`.
    pub fn enable_filter(self: &Rc<Self>) {
        let view = Rc::downgrade(self);
        self.filter.connect_changed(move || {
            if let Some(view) = view.upgrade() {
                view.render();
            }
        });
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.container
    }

    pub fn current_tab(&self) -> LibraryTab {
        *self.current_tab.borrow()
    }

    pub fn set_loading(&self, loading: bool) {
        self.sync_spinner.set_spinning(loading);
    }

    pub fn set_authenticated(&self, authenticated: bool) {
        self.is_authenticated.set(authenticated);
        self.playlist_view.set_authenticated(authenticated);
    }

    pub fn show_playlists_tab(&self) {
        self.tab_playlists_btn.add_css_class("active");
        self.tab_likes_btn.remove_css_class("active");
        self.tab_history_btn.remove_css_class("active");
        self.tab_stash_btn.remove_css_class("active");
        self.stack.set_visible_child_name("playlists");
        *self.current_tab.borrow_mut() = LibraryTab::Playlists;
    }

    /// Replaces the track list. Rows are only rebuilt when something visible changed, so a
    /// background sync never resets the scroll position.
    pub fn set_tracks(&self, tracks: Vec<Track>) {
        let tab = self.current_tab();
        let key = format!(
            "{:?}|{}|{:?}",
            tab,
            self.is_authenticated.get(),
            tracks
                .iter()
                .map(|t| (t.id, t.user_favorite))
                .collect::<Vec<_>>()
        );
        if self.rendered_key.replace(key.clone()) == key {
            return;
        }

        self.show_tab_tracks(tab, tracks);
    }

    /// Stores a freshly loaded list and shows it, keeping the filter while the tab stays the same.
    fn show_tab_tracks(&self, tab: LibraryTab, tracks: Vec<Track>) {
        if self.shown_tab.replace(Some(tab)) != Some(tab) {
            self.filter.reset();
        }
        self.unliked.borrow_mut().clear();
        self.filter.set_visible(!tracks.is_empty());
        *self.all_tracks.borrow_mut() = tracks;
        self.render();
    }

    fn render(&self) {
        let Some(tab) = self.shown_tab.get() else {
            return;
        };
        status::clear(&self.tracks_flow);
        let shown: Vec<Track> = {
            let all = self.all_tracks.borrow();
            let shown = self.filter.arrange(&all);
            shown.into_iter().map(|i| all[i].clone()).collect()
        };
        *self.current_tracks.borrow_mut() = shown.clone();

        if self.all_tracks.borrow().is_empty() {
            if let Some(page) = self.empty_page(tab) {
                self.tracks_flow.append(&page);
            }
            return;
        }
        if shown.is_empty() {
            self.tracks_flow.append(&status::message(
                Icon::Search,
                "No matches",
                "Nothing here has that in its title or artist.",
            ));
            return;
        }

        if tab == LibraryTab::Stash {
            let sizes = self.download_sizes.borrow();
            let total: u64 = shown.iter().filter_map(|t| sizes.get(&t.id)).sum();
            self.tracks_flow.append(
                &gtk::Label::builder()
                    .label(format!(
                        "{} downloaded · {:.1} MB",
                        shown.len(),
                        megabytes(total)
                    ))
                    .css_classes(["track-card-artist"])
                    .xalign(0.0)
                    .margin_bottom(4)
                    .build(),
            );
        }

        let handlers = self.row_handlers();
        for (index, track) in shown.iter().enumerate() {
            let options = self.row_options(tab, track);
            let row = track_row::build(&self.current_tracks, index, track, &handlers, options);
            if self.unliked.borrow().contains(&track.id) {
                row.set_opacity(UNLIKED_OPACITY);
            }
            self.tracks_flow.append(&row);
        }
    }

    fn empty_page(&self, tab: LibraryTab) -> Option<gtk::Box> {
        let (icon, title, body) = match tab {
            LibraryTab::Likes if self.is_authenticated.get() => (
                Icon::Star,
                "No liked tracks yet",
                "Tracks you star show up here.",
            ),
            LibraryTab::Likes => (
                Icon::Star,
                "No liked tracks yet",
                "Sign in from Settings to sync your SoundCloud likes.",
            ),
            LibraryTab::History => (
                Icon::History,
                "Nothing played yet",
                "Tracks you listen to show up here.",
            ),
            LibraryTab::Stash => (
                Icon::Download,
                "No downloads yet",
                "Right-click a track and choose Download for Offline.",
            ),
            LibraryTab::Playlists => return None,
        };
        Some(status::message(icon, title, body))
    }

    fn row_options(&self, tab: LibraryTab, track: &Track) -> TrackRowOptions {
        let track_id = track.id;
        match tab {
            LibraryTab::Likes => {
                let unliked = Rc::clone(&self.unliked);
                TrackRowOptions {
                    liked: !self.unliked.borrow().contains(&track_id),
                    on_liked: Some(Box::new(move |row: &gtk::Box, liked: bool| {
                        if liked {
                            unliked.borrow_mut().remove(&track_id);
                        } else {
                            unliked.borrow_mut().insert(track_id);
                        }
                        row.set_opacity(if liked { 1.0 } else { UNLIKED_OPACITY });
                    }) as track_row::LikeHook),
                    ..Default::default()
                }
            }
            LibraryTab::Stash => {
                let size = self.download_sizes.borrow().get(&track_id).copied();
                let remove = Rc::clone(&self.on_remove_stash);
                TrackRowOptions {
                    liked: track.user_favorite.unwrap_or(false),
                    detail: size.map(|size| format!("{:.1} MB", megabytes(size))),
                    trailing: Some(TrailingAction {
                        icon: Icon::Trash,
                        filled: false,
                        tooltip: "Remove download",
                        on_click: Box::new(move |_| {
                            if let Some(ref cb) = *remove.borrow() {
                                cb(track_id);
                            }
                        }),
                    }),
                    ..Default::default()
                }
            }
            LibraryTab::History | LibraryTab::Playlists => TrackRowOptions {
                liked: track.user_favorite.unwrap_or(false),
                ..Default::default()
            },
        }
    }

    pub fn set_playlists(&self, playlists: Vec<Playlist>) {
        self.playlist_view.set_playlists(playlists);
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

    pub fn connect_play_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_play_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_play_queue<F: Fn(Vec<Track>, usize) + 'static>(&self, f: F) {
        *self.on_play_queue.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_like_track<F: Fn(Track, bool) + 'static>(&self, f: F) {
        *self.on_like_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_tab_change<F: Fn(LibraryTab) + 'static>(&self, f: F) {
        *self.on_tab_change.borrow_mut() = Some(Box::new(f));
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

    pub fn connect_remove_stash<F: Fn(u64) + 'static>(&self, f: F) {
        *self.on_remove_stash.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_stash_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_stash_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_stash_checker<F: Fn(u64) -> bool + 'static>(&self, f: F) {
        *self.is_stashed_fn.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_refresh<F: Fn(LibraryTab) + 'static>(&self, f: F) {
        *self.on_refresh.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_add_to_playlist<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_add_to_playlist.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_stashed_tracks(&self, items: Vec<(Track, String, u64)>) {
        // This list shares its container with Likes and History
        if self.current_tab() != LibraryTab::Stash {
            return;
        }
        self.rendered_key.borrow_mut().clear();
        *self.download_sizes.borrow_mut() =
            items.iter().map(|(t, _, size)| (t.id, *size)).collect();
        let tracks = items.into_iter().map(|(track, _, _)| track).collect();
        self.show_tab_tracks(LibraryTab::Stash, tracks);
    }
}

fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}
