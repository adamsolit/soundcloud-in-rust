use crate::ui::Callback;
use crate::ui::context_menu::QueuePlace;
use crate::ui::icons::{self, Icon};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use crate::models::search::{SearchFilter, SearchResultItem, SearchResults};
use crate::models::track::Track;
use crate::ui::cover_card;
use crate::ui::recent_list::RecentList;
use crate::ui::status;
use crate::ui::track_row::{self, TrackRowHandlers, TrackRowOptions};
use crate::ui::views::stream::format_count;

type RecentHook = dyn Fn(&[String]);

pub struct SearchView {
    container: gtk::Box,
    search_entry: gtk::SearchEntry,
    filter_box: gtk::Box,
    results_box: gtk::Box,
    loading_spinner: gtk::Spinner,
    current_filter: Rc<RefCell<SearchFilter>>,
    current_query: Rc<RefCell<String>>,
    search_generation: Rc<std::cell::Cell<u64>>,
    /// Set while `open` fills in the query, which GTK reports as clearing it first.
    filling_in: Rc<std::cell::Cell<bool>>,
    on_search: Callback<dyn Fn(String, SearchFilter)>,
    on_play_track: Callback<dyn Fn(Track)>,
    on_play_queue: Callback<dyn Fn(Vec<Track>, usize)>,
    on_like_track: Callback<dyn Fn(Track, bool)>,
    on_select_track: Callback<dyn Fn(Track)>,
    on_select_user: Callback<dyn Fn(u64)>,
    on_select_playlist: Callback<dyn Fn(u64)>,
    on_queue_track: Callback<dyn Fn(Track, QueuePlace)>,
    on_add_to_playlist: Callback<dyn Fn(Track)>,
    on_stash_track: Callback<dyn Fn(Track)>,
    is_stashed_fn: Callback<dyn Fn(u64) -> bool>,
    current_tracks: Rc<RefCell<Vec<Track>>>,
    explore_tracks: Rc<RefCell<Vec<Track>>>,
    explore_suggestions: Rc<RefCell<Vec<String>>>,
    explore_loaded: Rc<std::cell::Cell<bool>>,
    showing_results: std::cell::Cell<bool>,
    /// Address of the next page of results; `None` when there are no more.
    next_page: Rc<RefCell<Option<String>>>,
    loading_more: Rc<std::cell::Cell<bool>>,
    on_load_more: Callback<dyn Fn(String, String, SearchFilter)>,
    recent: Rc<RefCell<Vec<String>>>,
    recent_list: Option<Rc<RecentList>>,
    on_recent_changed: Callback<RecentHook>,
}

const MAX_RECENT: usize = 8;

/// In the order of their chips.
const FILTERS: [(SearchFilter, &str); 4] = [
    (SearchFilter::All, "Everything"),
    (SearchFilter::Tracks, "Tracks"),
    (SearchFilter::Playlists, "Playlists"),
    (SearchFilter::Users, "People"),
];

/// Puts `query` at the front of the recent searches.
fn push_recent(recent: &mut Vec<String>, query: &str) {
    let query = query.trim();
    if query.chars().count() < 2 || crate::url_handler::is_soundcloud_url(query) {
        return;
    }
    let lower = query.to_lowercase();
    recent.retain(|old| old.to_lowercase() != lower);
    recent.insert(0, query.to_string());
    recent.truncate(MAX_RECENT);
}

impl Default for SearchView {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchView {
    pub fn new() -> Self {
        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(14)
            .margin_bottom(0)
            .margin_start(20)
            .margin_end(6)
            .hexpand(true)
            .vexpand(true)
            .build();

        // Top Search Bar
        let search_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_end(14)
            .hexpand(true)
            .build();

        let search_entry = gtk::SearchEntry::builder()
            .placeholder_text("Search, or paste a SoundCloud link")
            .css_classes(["sc-search-entry"])
            .hexpand(true)
            .build();

        icons::replace_search_icons(&search_entry);

        let loading_spinner = gtk::Spinner::builder()
            .spinning(false)
            .visible(false)
            .valign(gtk::Align::Center)
            .build();

        search_row.append(&search_entry);
        search_row.append(&loading_spinner);
        container.append(&search_row);

        // Filter chips row (hidden until user enters a search query)
        let filter_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .margin_end(14)
            .visible(false)
            .build();

        let current_filter = Rc::new(RefCell::new(SearchFilter::All));

        let current_query = Rc::new(RefCell::new(String::new()));
        let search_generation = Rc::new(std::cell::Cell::new(0u64));
        let on_search: Callback<dyn Fn(String, SearchFilter)> = Rc::new(RefCell::new(None));

        for (filter_type, label) in FILTERS {
            let chip = gtk::Button::builder()
                .label(label)
                .css_classes(["filter-chip"])
                .build();

            if filter_type == SearchFilter::All {
                chip.add_css_class("active");
            }

            let filter_box_clone = filter_box.clone();
            let chip_clone = chip.clone();
            let cf = Rc::clone(&current_filter);
            let q_chip = Rc::clone(&current_query);
            let search_cb_chip = Rc::clone(&on_search);

            chip.connect_clicked(move |_| {
                let mut child = filter_box_clone.first_child();
                while let Some(w) = child {
                    w.remove_css_class("active");
                    child = w.next_sibling();
                }
                chip_clone.add_css_class("active");
                *cf.borrow_mut() = filter_type;

                // Re-run search immediately if there is an active query
                let q = q_chip.borrow().clone();
                if !q.is_empty()
                    && let Some(ref cb) = *search_cb_chip.borrow()
                {
                    cb(q, filter_type);
                }
            });

            filter_box.append(&chip);
        }

        // The list of recent searches opens over this part
        let page = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(6)
            .build();
        page.append(&filter_box);

        // Results listing
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .build();
        crate::ui::smooth_scroll::attach(&scrolled);

        let results_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .margin_end(14)
            .hexpand(true)
            .build();

        scrolled.set_child(Some(&results_box));
        page.append(&scrolled);
        let page = gtk::Overlay::builder().child(&page).build();
        container.append(&page);

        // Connect search entry with panic-safe epoch debounce (zero panics across FFI boundaries)
        let search_cb = Rc::clone(&on_search);
        let q_store = Rc::clone(&current_query);
        let f_store = Rc::clone(&current_filter);
        let gen_store = Rc::clone(&search_generation);
        let filter_box_entry = filter_box.clone();
        let filling_in: Rc<std::cell::Cell<bool>> = Rc::default();
        let is_filling_in = Rc::clone(&filling_in);

        search_entry.connect_search_changed(move |entry| {
            let query = entry.text().trim().to_string();
            if is_filling_in.get() || query == *q_store.borrow() {
                return; // Opened by `open` or a suggestion, which searched at once
            }
            *q_store.borrow_mut() = query.clone();

            let next_gen = gen_store.get().wrapping_add(1);
            gen_store.set(next_gen);

            if query.is_empty() {
                filter_box_entry.set_visible(false);
                if let Some(ref cb) = *search_cb.borrow() {
                    cb(String::new(), SearchFilter::All);
                }
                return;
            }

            filter_box_entry.set_visible(true);

            let search_cb_inner = Rc::clone(&search_cb);
            let f_store_inner = Rc::clone(&f_store);
            let gen_check = Rc::clone(&gen_store);
            let query_inner = query.clone();

            glib::timeout_add_local_once(Duration::from_millis(300), move || {
                if gen_check.get() == next_gen {
                    let filter = *f_store_inner.borrow();
                    if let Some(ref cb) = *search_cb_inner.borrow() {
                        cb(query_inner, filter);
                    }
                }
            });
        });

        let on_play_track = Rc::new(RefCell::new(None));
        let on_play_queue = Rc::new(RefCell::new(None));
        let on_like_track = Rc::new(RefCell::new(None));
        let on_select_track = Rc::new(RefCell::new(None));
        let on_select_user = Rc::new(RefCell::new(None));
        let on_select_playlist = Rc::new(RefCell::new(None));
        let on_queue_track = Rc::new(RefCell::new(None));
        let on_add_to_playlist = Rc::new(RefCell::new(None));
        let on_stash_track = Rc::new(RefCell::new(None));
        let is_stashed_fn = Rc::new(RefCell::new(None));
        let current_tracks = Rc::new(RefCell::new(Vec::new()));
        let explore_tracks = Rc::new(RefCell::new(Vec::new()));
        let explore_suggestions = Rc::new(RefCell::new(Vec::new()));
        let explore_loaded = Rc::new(std::cell::Cell::new(false));

        let mut view = Self {
            container,
            search_entry,
            filter_box,
            results_box,
            loading_spinner,
            current_filter,
            current_query,
            search_generation,
            filling_in,
            on_search,
            on_play_track,
            on_play_queue,
            on_like_track,
            on_select_track,
            on_select_user,
            on_select_playlist,
            on_queue_track,
            on_add_to_playlist,
            on_stash_track,
            is_stashed_fn,
            current_tracks,
            explore_tracks,
            explore_suggestions,
            explore_loaded,
            showing_results: Default::default(),
            next_page: Default::default(),
            loading_more: Default::default(),
            on_load_more: Rc::new(RefCell::new(None)),
            recent: Default::default(),
            recent_list: None,
            on_recent_changed: Rc::new(RefCell::new(None)),
        };
        {
            let (next, loading) = (Rc::clone(&view.next_page), Rc::clone(&view.loading_more));
            let (query, filter) = (
                Rc::clone(&view.current_query),
                Rc::clone(&view.current_filter),
            );
            let load = Rc::clone(&view.on_load_more);
            crate::ui::load_more::attach(&scrolled, move || {
                let page = next.borrow().clone();
                if let Some(page) = page
                    && !loading.replace(true)
                    && let Some(ref cb) = *load.borrow()
                {
                    cb(page, query.borrow().clone(), *filter.borrow());
                }
            });
        }
        view.attach_recent_list(&page);
        view.render_explore();
        view
    }

    /// Starts a search without waiting for more typing.
    fn search_now(&self) -> impl Fn(&str) + 'static {
        let (entry, filter_box) = (self.search_entry.clone(), self.filter_box.clone());
        let (query, filter) = (
            Rc::clone(&self.current_query),
            Rc::clone(&self.current_filter),
        );
        let (generation, filling_in) = (
            Rc::clone(&self.search_generation),
            Rc::clone(&self.filling_in),
        );
        let on_search = Rc::clone(&self.on_search);
        move |term| {
            // Cancels a search that was about to start
            generation.set(generation.get().wrapping_add(1));
            *query.borrow_mut() = term.to_string();
            filling_in.set(true);
            entry.set_text(term);
            filling_in.set(false);
            entry.set_position(-1);
            filter_box.set_visible(true);
            let filter = *filter.borrow();
            if let Some(ref cb) = *on_search.borrow() {
                cb(term.to_string(), filter);
            }
        }
    }

    /// Adds a search to the recent ones.
    fn remember(&self) -> impl Fn(&str) + 'static {
        let recent = Rc::clone(&self.recent);
        let changed = Rc::clone(&self.on_recent_changed);
        move |query| {
            push_recent(&mut recent.borrow_mut(), query);
            if let Some(ref cb) = *changed.borrow() {
                cb(&recent.borrow());
            }
        }
    }

    /// The same for the current search, once one of its results was used.
    fn remember_query(&self) -> impl Fn() + 'static {
        let (query, remember) = (Rc::clone(&self.current_query), self.remember());
        move || remember(&query.borrow())
    }

    fn attach_recent_list(&mut self, page: &gtk::Overlay) {
        let (search, remember) = (self.search_now(), self.remember());
        let pick = move |query: &str| {
            remember(query);
            search(query);
        };
        let (recent, changed) = (Rc::clone(&self.recent), Rc::clone(&self.on_recent_changed));
        let list = RecentList::attach(&self.search_entry, Rc::clone(&recent), pick, move || {
            if let Some(ref cb) = *changed.borrow() {
                cb(&recent.borrow());
            }
        });

        list.widget().set_margin_end(14);
        page.add_overlay(list.widget());

        let (weak, filling_in) = (Rc::downgrade(&list), Rc::clone(&self.filling_in));
        self.search_entry.connect_changed(move |_| {
            if !filling_in.get()
                && let Some(list) = weak.upgrade()
            {
                list.narrow();
            }
        });
        // Enter marks a search worth keeping, unlike every half-typed word
        let (weak, remember) = (Rc::downgrade(&list), self.remember());
        self.search_entry.connect_activate(move |entry| {
            remember(&entry.text());
            if let Some(list) = weak.upgrade() {
                list.close();
            }
        });
        self.recent_list = Some(list);
    }

    pub fn set_recent(&self, recent: Vec<String>) {
        *self.recent.borrow_mut() = recent;
    }

    pub fn connect_recent_changed<F: Fn(&[String]) + 'static>(&self, f: F) {
        *self.on_recent_changed.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_load_more<F: Fn(String, String, SearchFilter) + 'static>(&self, f: F) {
        *self.on_load_more.borrow_mut() = Some(Box::new(f));
    }

    pub fn focus_search(&self) {
        self.search_entry.grab_focus();
        if let Some(ref list) = self.recent_list {
            list.open();
        }
    }

    pub fn current_query(&self) -> String {
        self.current_query.borrow().clone()
    }

    pub fn current_filter(&self) -> SearchFilter {
        *self.current_filter.borrow()
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.container
    }

    /// Placeholders for a first search; later ones keep the old results until new ones arrive.
    pub fn show_skeleton_if_exploring(&self) {
        if !self.showing_results.replace(true) {
            status::clear(&self.results_box);
            self.results_box.append(&status::skeleton_rows(8));
        }
    }

    pub fn set_loading(&self, loading: bool) {
        self.loading_spinner.set_visible(loading);
        self.loading_spinner.set_spinning(loading);
    }

    pub fn is_explore_loaded(&self) -> bool {
        self.explore_loaded.get()
    }

    pub fn set_explore_suggestions(&self, suggestions: Vec<String>) {
        *self.explore_suggestions.borrow_mut() = suggestions;
        if self.current_query.borrow().is_empty() {
            self.render_explore();
        }
    }

    pub fn set_explore_tracks(&self, tracks: Vec<Track>) {
        *self.explore_tracks.borrow_mut() = tracks;
        self.explore_loaded.set(true);
        if self.current_query.borrow().is_empty() {
            self.render_explore();
        }
    }

    /// Shows the results for `query`, or the start of the page if it is empty. Results that are
    /// still there are kept.
    pub fn open(&self, query: &str, filter: SearchFilter) {
        let is_open = *self.current_query.borrow() == query
            && self.search_entry.text().trim() == query
            && self.current_filter() == filter;
        if is_open {
            return;
        }
        // Cancels a search that was about to start
        self.search_generation
            .set(self.search_generation.get().wrapping_add(1));
        *self.current_query.borrow_mut() = query.to_string();
        self.filling_in.set(true);
        self.search_entry.set_text(query);
        self.filling_in.set(false);
        self.search_entry.set_position(-1);
        self.filter_box.set_visible(!query.is_empty());
        self.select_filter(filter);
        if let Some(ref cb) = *self.on_search.borrow() {
            cb(query.to_string(), filter);
        }
    }

    fn select_filter(&self, filter: SearchFilter) {
        *self.current_filter.borrow_mut() = filter;
        let active = FILTERS.iter().position(|(f, _)| *f == filter);
        let mut child = self.filter_box.first_child();
        let mut idx = 0;
        while let Some(w) = child {
            if Some(idx) == active {
                w.add_css_class("active");
            } else {
                w.remove_css_class("active");
            }
            idx += 1;
            child = w.next_sibling();
        }
    }

    pub fn render_explore(&self) {
        self.showing_results.set(false);
        self.next_page.borrow_mut().take();
        self.filter_box.set_visible(false);
        self.select_filter(SearchFilter::All);

        while let Some(child) = self.results_box.first_child() {
            self.results_box.remove(&child);
        }

        // 1. Suggested searches / Explore chips
        let suggest_header = gtk::Label::builder()
            .label("Explore")
            .css_classes(["section-label"])
            .halign(gtk::Align::Start)
            .margin_top(4)
            .build();
        self.results_box.append(&suggest_header);

        let custom_suggestions = self.explore_suggestions.borrow().clone();
        let suggestions: Vec<String> = if !custom_suggestions.is_empty() {
            custom_suggestions
        } else {
            vec![
                "Trending",
                "Podcasts",
                "Audiobooks",
                "Ambient",
                "Acoustic",
                "Electronic",
                "Indie",
                "Lo-Fi",
            ]
            .into_iter()
            .map(String::from)
            .collect()
        };

        self.results_box.append(&self.chip_row(suggestions));

        // 2. Recommended / Trending tracks
        let rec_header = gtk::Label::builder()
            .label("Recommended")
            .css_classes(["section-label"])
            .halign(gtk::Align::Start)
            .margin_top(6)
            .build();
        self.results_box.append(&rec_header);

        let tracks = self.explore_tracks.borrow().clone();
        if tracks.is_empty() {
            self.results_box.append(&if self.explore_loaded.get() {
                status::message(
                    Icon::Note,
                    "No recommendations right now",
                    "Try a suggestion above.",
                )
                .upcast::<gtk::Widget>()
            } else {
                cover_card::skeleton(12).upcast()
            });
            return;
        }

        *self.current_tracks.borrow_mut() = tracks.clone();
        let handlers = self.row_handlers();
        let grid = cover_card::grid();
        for (index, track) in tracks.iter().enumerate() {
            let card = cover_card::track(&self.current_tracks, index, track, &handlers);
            cover_card::append(&grid, &card);
        }
        self.results_box.append(&grid);
    }

    /// Suggested searches on one scrollable line, like the category bar on Discover: a FlowBox
    /// aligns chips of very different widths to a grid, which leaves uneven gaps.
    fn chip_row(&self, terms: Vec<String>) -> gtk::ScrolledWindow {
        let chips_flow = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();
        let chips_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External) // Scrolls, without a bar over the chips
            .vscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(34)
            .margin_bottom(6)
            .child(&chips_flow)
            .build();
        crate::ui::smooth_scroll::attach(&chips_scroller);
        for term in terms {
            let chip = gtk::Button::builder()
                .label(&term)
                .css_classes(["filter-chip"])
                .halign(gtk::Align::Start)
                .build();
            let search = self.search_now();
            chip.connect_clicked(move |_| search(&term));
            chips_flow.append(&chip);
        }
        chips_scroller
    }

    pub fn set_results(&self, results: SearchResults) {
        self.filter_box.set_visible(true);
        self.loading_more.set(false);
        *self.next_page.borrow_mut() = results.next_href.clone();
        while let Some(child) = self.results_box.first_child() {
            self.results_box.remove(&child);
        }

        if results.collection.is_empty() {
            self.current_tracks.borrow_mut().clear();
            self.results_box.append(&status::message(
                Icon::Search,
                "No matches",
                "Try another spelling or a different filter.",
            ));
            return;
        }

        self.current_tracks.borrow_mut().clear();
        self.append_items(results.collection);
    }

    /// Adds the page that was loaded from `page`, unless other results are on screen by now.
    pub fn append_results(&self, page: &str, results: SearchResults) {
        if self.next_page.borrow().as_deref() != Some(page) {
            return;
        }
        *self.next_page.borrow_mut() = results.next_href;
        self.append_items(results.collection);
        self.loading_more.set(false);
    }

    /// Gives up on further pages until the next search.
    pub fn stop_loading_more(&self) {
        self.next_page.borrow_mut().take();
        self.loading_more.set(false);
    }

    fn append_items(&self, items: Vec<SearchResultItem>) {
        // All tracks first: a row plays the shared list, so it has to be complete
        let first = self.current_tracks.borrow().len();
        self.current_tracks
            .borrow_mut()
            .extend(items.iter().filter_map(|item| match item {
                SearchResultItem::Track(track) => Some(track.clone()),
                _ => None,
            }));
        let mut track_idx = first;
        for item in items {
            match item {
                SearchResultItem::Track(track) => {
                    let card = self.create_track_row(track, track_idx);
                    track_idx += 1;
                    self.results_box.append(&card);
                }
                SearchResultItem::Playlist(playlist) => {
                    let card = self.create_playlist_row(playlist);
                    self.results_box.append(&card);
                }
                SearchResultItem::User(user) => {
                    let card = self.create_user_row(user);
                    self.results_box.append(&card);
                }
                SearchResultItem::Unknown => {}
            }
        }
    }

    fn create_track_row(&self, track: Track, track_idx: usize) -> gtk::Box {
        let options = TrackRowOptions {
            liked: track.user_favorite.unwrap_or(false),
            title_opens_details: true,
            ..Default::default()
        };
        track_row::build(
            &self.current_tracks,
            track_idx,
            &track,
            &self.row_handlers(),
            options,
        )
    }

    /// Shown instead of results when a search fails. Retry repeats the current query.
    pub fn set_error(&self) {
        self.current_tracks.borrow_mut().clear();
        status::clear(&self.results_box);
        let query = Rc::clone(&self.current_query);
        let filter = Rc::clone(&self.current_filter);
        let on_search = Rc::clone(&self.on_search);
        self.results_box.append(&status::error(
            "Search failed",
            "Check your connection and try again.",
            move || {
                let (query, filter) = (query.borrow().clone(), *filter.borrow());
                if let Some(ref cb) = *on_search.borrow() {
                    cb(query, filter);
                }
            },
        ));
    }

    fn row_handlers(&self) -> TrackRowHandlers {
        TrackRowHandlers {
            play_queue: Rc::clone(&self.on_play_queue),
            like: Rc::clone(&self.on_like_track),
            add_to_playlist: Rc::clone(&self.on_add_to_playlist),
            queue: Rc::clone(&self.on_queue_track),
            select: Rc::clone(&self.on_select_track),
            artist: Some(Rc::clone(&self.on_select_user)),
            stash: Rc::clone(&self.on_stash_track),
            is_stashed: Rc::clone(&self.is_stashed_fn),
        }
    }

    fn create_playlist_row(&self, playlist: crate::models::playlist::Playlist) -> gtk::Box {
        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["track-card"])
            .hexpand(true)
            .build();

        let icon = gtk::Image::builder()
            .paintable(&icons::paintable(Icon::Playlist, false))
            .pixel_size(44)
            .css_classes(["track-card-artwork"])
            .valign(gtk::Align::Center)
            .build();

        crate::ui::image_loader::load_into_image(
            &icon,
            playlist.artwork_url.as_deref(),
            Icon::Playlist,
        );

        let info_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();

        let title_lbl = gtk::Label::builder()
            .label(&playlist.title)
            .css_classes(["track-card-title"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let count_str = format!("Playlist • {} tracks", playlist.track_count.unwrap_or(0));
        let count_lbl = gtk::Label::builder()
            .label(&count_str)
            .css_classes(["track-card-artist"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        info_box.append(&title_lbl);
        info_box.append(&count_lbl);

        row.append(&icon);
        row.append(&info_box);

        let click_g = gtk::GestureClick::new();
        let pl_id = playlist.id;
        let select_pl_cb = Rc::clone(&self.on_select_playlist);
        click_g.connect_pressed(move |_g, _n, _x, _y| {
            if let Some(ref cb) = *select_pl_cb.borrow() {
                cb(pl_id);
            }
        });
        row.add_controller(click_g);
        row.set_tooltip_text(Some("Click to open playlist"));

        row
    }

    fn create_user_row(&self, user: crate::models::user::UserProfile) -> gtk::Box {
        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["track-card"])
            .hexpand(true)
            .build();

        let avatar = gtk::Image::builder()
            .paintable(&icons::paintable(Icon::Person, false))
            .pixel_size(44)
            .css_classes(["track-card-artwork", "avatar-round"])
            .valign(gtk::Align::Center)
            .build();

        crate::ui::image_loader::load_into_image(&avatar, user.avatar_url.as_deref(), Icon::Person);

        let info_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();

        let name_lbl = gtk::Label::builder()
            .label(&user.username)
            .css_classes(["track-card-title"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let stats_str = format!(
            "Creator • {} followers • {} tracks",
            format_count(user.followers_count.unwrap_or(0)),
            user.track_count.unwrap_or(0)
        );

        let stats_lbl = gtk::Label::builder()
            .label(&stats_str)
            .css_classes(["track-card-artist"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        info_box.append(&name_lbl);
        info_box.append(&stats_lbl);

        row.append(&avatar);
        row.append(&info_box);

        // Click on artist card opens their artist profile
        let click_g = gtk::GestureClick::new();
        let user_id = user.id;
        let select_user_cb = Rc::clone(&self.on_select_user);
        click_g.connect_pressed(move |_g, _n, _x, _y| {
            if let Some(ref cb) = *select_user_cb.borrow() {
                cb(user_id);
            }
        });
        row.add_controller(click_g);
        row.set_tooltip_text(Some(&format!("View profile of @{}", user.username)));

        row
    }

    pub fn connect_search<F: Fn(String, SearchFilter) + 'static>(&self, f: F) {
        *self.on_search.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_play_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_play_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_play_queue<F: Fn(Vec<Track>, usize) + 'static>(&self, f: F) {
        let remember = self.remember_query();
        *self.on_play_queue.borrow_mut() = Some(Box::new(move |tracks, index| {
            remember();
            f(tracks, index);
        }));
    }

    pub fn connect_like_track<F: Fn(Track, bool) + 'static>(&self, f: F) {
        *self.on_like_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_select_track<F: Fn(Track) + 'static>(&self, f: F) {
        let remember = self.remember_query();
        *self.on_select_track.borrow_mut() = Some(Box::new(move |track| {
            remember();
            f(track);
        }));
    }

    pub fn connect_select_user<F: Fn(u64) + 'static>(&self, f: F) {
        let remember = self.remember_query();
        *self.on_select_user.borrow_mut() = Some(Box::new(move |user| {
            remember();
            f(user);
        }));
    }

    pub fn connect_stash_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_stash_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_stash_checker<F: Fn(u64) -> bool + 'static>(&self, f: F) {
        *self.is_stashed_fn.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_queue_track<F: Fn(Track, QueuePlace) + 'static>(&self, f: F) {
        *self.on_queue_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_add_to_playlist<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_add_to_playlist.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_select_playlist<F: Fn(u64) + 'static>(&self, f: F) {
        let remember = self.remember_query();
        *self.on_select_playlist.borrow_mut() = Some(Box::new(move |playlist| {
            remember();
            f(playlist);
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_searches_are_short_unique_and_newest_first() {
        let mut recent = Vec::new();
        for query in ["lofi", "jazz", "LoFi ", "x", "https://soundcloud.com/a/b"] {
            push_recent(&mut recent, query);
        }
        assert_eq!(recent, ["LoFi", "jazz"]);
        for i in 0..20 {
            push_recent(&mut recent, &format!("query {i}"));
        }
        assert_eq!(recent.len(), MAX_RECENT);
        assert_eq!(recent[0], "query 19");
    }
}
