use crate::ui::Callback;
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

use crate::models::comment::Comment;
use crate::models::track::{Track, format_milliseconds};
use crate::ui::waveform_widget::WaveformWidget;

pub struct TrackDetailView {
    scrolled: gtk::ScrolledWindow,
    container: gtk::Box,
    artwork: gtk::Image,
    title_label: gtk::Label,
    artist_label: gtk::Label,
    genre_label: gtk::Label,
    btn_back: gtk::Button,
    btn_play: gtk::Button,
    btn_like: gtk::Button,
    btn_add_playlist: gtk::Button,
    btn_stash: gtk::Button,
    waveform: Rc<WaveformWidget>,
    comment_input: gtk::Entry,
    btn_post_comment: gtk::Button,
    comments_list: gtk::Box,
    bookmark_input: gtk::Entry,
    btn_add_bookmark: gtk::Button,
    bookmarks_list: gtk::Box,
    comments_section: gtk::Box,
    bookmarks_section: gtk::Box,
    tab_comments_btn: gtk::Button,
    tab_bookmarks_btn: gtk::Button,
    current_track: Rc<RefCell<Option<Track>>>,
    is_liked: Rc<std::cell::Cell<bool>>,
    current_position_ms: Rc<RefCell<u64>>,
    on_play_track: Callback<dyn Fn(Track)>,
    on_like_track: Callback<dyn Fn(Track, bool)>,
    on_add_to_playlist: Callback<dyn Fn(Track)>,
    on_seek: Callback<dyn Fn(f64)>,
    on_jump_timestamp: Callback<dyn Fn(Track, u64)>,
    on_post_comment: Callback<dyn Fn(u64, String, u64)>,
    on_select_user: Callback<dyn Fn(u64)>,
    on_add_bookmark: Callback<dyn Fn(u64, u64, String)>,
    on_edit_bookmark: Callback<dyn Fn(i64, String)>,
    on_delete_bookmark: Callback<dyn Fn(i64)>,
    on_stash_toggle: Callback<dyn Fn()>,
}

impl Default for TrackDetailView {
    fn default() -> Self {
        Self::new()
    }
}

impl TrackDetailView {
    pub fn new() -> Self {
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .build();

        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .margin_top(14)
            .margin_bottom(24)
            .margin_start(20)
            .margin_end(20)
            .hexpand(true)
            .build();

        scrolled.set_child(Some(&container));

        let btn_back =
            crate::ui::icon_label_button("go-previous-symbolic", "Back", &["filter-chip"]);
        btn_back.set_halign(gtk::Align::Start);
        container.append(&btn_back);

        // 1. Hero Header
        let hero_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(20)
            .build();

        let artwork = gtk::Image::builder()
            .pixel_size(120)
            .icon_name("audio-x-generic-symbolic")
            .css_classes(["player-artwork"])
            .build();

        let meta_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();

        let title_label = gtk::Label::builder()
            .label("Track Title")
            .css_classes(["brand-label"])
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let artist_label = gtk::Label::builder()
            .label("Artist Name")
            .css_classes(["track-card-artist"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let genre_label = gtk::Label::builder()
            .label("Audio")
            .css_classes(["tag"])
            .halign(gtk::Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let actions_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();

        let btn_play = crate::ui::icon_label_button(
            "media-playback-start-symbolic",
            "Play",
            &["btn-pill-play"],
        );

        let btn_like = gtk::Button::builder()
            .icon_name("non-starred-symbolic")
            .css_classes(["btn-transport"])
            .tooltip_text("Like track")
            .build();

        let btn_add_playlist = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .css_classes(["btn-transport"])
            .tooltip_text("Add to Playlist")
            .build();

        let btn_stash = gtk::Button::builder()
            .icon_name("folder-download-symbolic")
            .css_classes(["btn-transport"])
            .tooltip_text("Stash track offline")
            .build();

        actions_row.append(&btn_play);
        actions_row.append(&btn_like);
        actions_row.append(&btn_add_playlist);
        actions_row.append(&btn_stash);

        meta_box.append(&title_label);
        meta_box.append(&artist_label);
        meta_box.append(&genre_label);
        meta_box.append(&actions_row);

        hero_box.append(&artwork);
        hero_box.append(&meta_box);
        container.append(&hero_box);

        // 2. Large Interactive Hero Waveform
        let wave_frame = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .css_classes(["waveform-card"])
            .build();

        let waveform = Rc::new(WaveformWidget::new(80));
        wave_frame.append(waveform.widget());
        container.append(&wave_frame);

        // Tab switcher row (Community Comments vs Personal Bookmarks)
        let tabs_switcher = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();

        let tab_comments_btn = gtk::Button::builder()
            .label("Comments")
            .css_classes(["filter-chip", "active"])
            .build();

        let tab_bookmarks_btn = gtk::Button::builder()
            .label("Bookmarks")
            .css_classes(["filter-chip"])
            .build();

        tabs_switcher.append(&tab_comments_btn);
        tabs_switcher.append(&tab_bookmarks_btn);
        container.append(&tabs_switcher);

        // 3. Comments Section
        let comments_section = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .hexpand(true)
            .build();

        let comment_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();

        let comment_input = gtk::Entry::builder()
            .placeholder_text("Comment at 0:00")
            .css_classes(["sc-search-entry"])
            .hexpand(true)
            .build();

        let btn_post_comment = gtk::Button::builder()
            .label("Post")
            .valign(gtk::Align::Center)
            .css_classes(["filter-chip"])
            .build();

        comment_box.append(&comment_input);
        comment_box.append(&btn_post_comment);
        comments_section.append(&comment_box);

        let comments_list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();
        comments_section.append(&comments_list);
        container.append(&comments_section);

        // 4. Personal Bookmarks Section
        let bookmarks_section = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .hexpand(true)
            .visible(false)
            .build();

        let bookmark_input_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();

        let bookmark_input = gtk::Entry::builder()
            .placeholder_text("Bookmark 0:00 as…")
            .css_classes(["sc-search-entry"])
            .hexpand(true)
            .build();

        let btn_add_bookmark = gtk::Button::builder()
            .label("Add (B)")
            .valign(gtk::Align::Center)
            .css_classes(["filter-chip"])
            .build();

        bookmark_input_box.append(&bookmark_input);
        bookmark_input_box.append(&btn_add_bookmark);
        bookmarks_section.append(&bookmark_input_box);

        let bookmarks_list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();
        bookmarks_section.append(&bookmarks_list);
        container.append(&bookmarks_section);

        // Connect tab toggling
        let c_sec_c = comments_section.clone();
        let b_sec_c = bookmarks_section.clone();
        let c_btn_c = tab_comments_btn.clone();
        let b_btn_c = tab_bookmarks_btn.clone();

        tab_comments_btn.connect_clicked({
            let c_sec_c = c_sec_c.clone();
            let b_sec_c = b_sec_c.clone();
            let c_btn_c = c_btn_c.clone();
            let b_btn_c = b_btn_c.clone();
            move |_| {
                c_sec_c.set_visible(true);
                b_sec_c.set_visible(false);
                c_btn_c.add_css_class("active");
                b_btn_c.remove_css_class("active");
            }
        });

        tab_bookmarks_btn.connect_clicked({
            let c_sec_c = c_sec_c.clone();
            let b_sec_c = b_sec_c.clone();
            let c_btn_c = c_btn_c.clone();
            let b_btn_c = b_btn_c.clone();
            move |_| {
                c_sec_c.set_visible(false);
                b_sec_c.set_visible(true);
                c_btn_c.remove_css_class("active");
                b_btn_c.add_css_class("active");
            }
        });

        let current_track: Rc<RefCell<Option<Track>>> = Rc::new(RefCell::new(None));
        let is_liked = Rc::new(std::cell::Cell::new(false));
        let current_position_ms = Rc::new(RefCell::new(0));
        let on_play_track: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_like_track: Callback<dyn Fn(Track, bool)> = Rc::new(RefCell::new(None));
        let on_add_to_playlist: Callback<dyn Fn(Track)> = Rc::new(RefCell::new(None));
        let on_seek: Callback<dyn Fn(f64)> = Rc::new(RefCell::new(None));
        let on_jump_timestamp: Callback<dyn Fn(Track, u64)> = Rc::new(RefCell::new(None));
        let on_post_comment: Callback<dyn Fn(u64, String, u64)> = Rc::new(RefCell::new(None));
        let on_select_user: Callback<dyn Fn(u64)> = Rc::new(RefCell::new(None));
        let on_add_bookmark: Callback<dyn Fn(u64, u64, String)> = Rc::new(RefCell::new(None));
        let on_edit_bookmark: Callback<dyn Fn(i64, String)> = Rc::new(RefCell::new(None));
        let on_delete_bookmark: Callback<dyn Fn(i64)> = Rc::new(RefCell::new(None));
        let on_stash_toggle: Callback<dyn Fn()> = Rc::new(RefCell::new(None));

        // Click artist label to open their artist profile
        let user_sel_cb = Rc::clone(&on_select_user);
        let track_user_c = Rc::clone(&current_track);
        let artist_click = gtk::GestureClick::new();
        artist_click.connect_pressed(move |_g, _n, _x, _y| {
            let uid_opt = track_user_c
                .borrow()
                .as_ref()
                .and_then(|t| t.user.as_ref().map(|u| u.id));
            if let Some(uid) = uid_opt
                && let Some(ref cb) = *user_sel_cb.borrow()
            {
                cb(uid);
            }
        });
        artist_label.add_controller(artist_click);
        artist_label.set_tooltip_text(Some("Click to view artist profile"));

        // Connect play button
        let track_play = Rc::clone(&current_track);
        let play_cb = Rc::clone(&on_play_track);
        btn_play.connect_clicked(move |_| {
            let track_opt = track_play.borrow().clone();
            if let Some(t) = track_opt
                && let Some(ref cb) = *play_cb.borrow()
            {
                cb(t);
            }
        });

        // Connect like button
        let track_like_c = Rc::clone(&current_track);
        let is_liked_c = Rc::clone(&is_liked);
        let like_cb = Rc::clone(&on_like_track);
        let btn_like_c = btn_like.clone();
        btn_like.connect_clicked(move |_| {
            let track_opt = track_like_c.borrow().clone();
            if let Some(t) = track_opt {
                let next = !is_liked_c.get();
                is_liked_c.set(next);
                if next {
                    btn_like_c.add_css_class("btn-heart-liked");
                    btn_like_c.set_icon_name("starred-symbolic");
                    btn_like_c.set_tooltip_text(Some("Unlike track"));
                } else {
                    btn_like_c.remove_css_class("btn-heart-liked");
                    btn_like_c.set_icon_name("non-starred-symbolic");
                    btn_like_c.set_tooltip_text(Some("Like track"));
                }
                if let Some(ref cb) = *like_cb.borrow() {
                    cb(t, next);
                }
            }
        });

        // Connect add to playlist button
        let track_add_pl_c = Rc::clone(&current_track);
        let add_pl_cb = Rc::clone(&on_add_to_playlist);
        btn_add_playlist.connect_clicked(move |_| {
            let track_opt = track_add_pl_c.borrow().clone();
            if let Some(t) = track_opt
                && let Some(ref cb) = *add_pl_cb.borrow()
            {
                cb(t);
            }
        });

        // Connect waveform seeking
        let seek_cb = Rc::clone(&on_seek);
        waveform.connect_seek(move |pct| {
            if let Some(ref cb) = *seek_cb.borrow() {
                cb(pct);
            }
        });

        // Connect post comment button
        let post_cb = Rc::clone(&on_post_comment);
        let track_post = Rc::clone(&current_track);
        let pos_post = Rc::clone(&current_position_ms);
        let input_c = comment_input.clone();

        btn_post_comment.connect_clicked(move |_| {
            let text = input_c.text().trim().to_string();
            if !text.is_empty()
                && let Some(ref t) = *track_post.borrow()
            {
                let pos = *pos_post.borrow();
                if let Some(ref cb) = *post_cb.borrow() {
                    cb(t.id, text, pos);
                }
                input_c.set_text("");
            }
        });

        // Connect add bookmark button and Enter key on input
        let do_add_bookmark = {
            let add_bm_cb = Rc::clone(&on_add_bookmark);
            let track_bm = Rc::clone(&current_track);
            let pos_bm = Rc::clone(&current_position_ms);
            let bm_input_c = bookmark_input.clone();
            move || {
                let text = bm_input_c.text().trim().to_string();
                let note = if text.is_empty() {
                    "Bookmark".to_string()
                } else {
                    text
                };
                if let Some(ref t) = *track_bm.borrow() {
                    let pos = *pos_bm.borrow();
                    if let Some(ref cb) = *add_bm_cb.borrow() {
                        cb(t.id, pos, note);
                    }
                    bm_input_c.set_text("");
                    clear_window_focus(&bm_input_c);
                }
            }
        };

        let do_add_bm_btn = do_add_bookmark.clone();
        btn_add_bookmark.connect_clicked(move |_| do_add_bm_btn());

        let do_add_bm_enter = do_add_bookmark;
        bookmark_input.connect_activate(move |_| do_add_bm_enter());

        // Connect stash toggle
        let stash_cb = Rc::clone(&on_stash_toggle);
        btn_stash.connect_clicked(move |_| {
            if let Some(ref cb) = *stash_cb.borrow() {
                cb();
            }
        });

        Self {
            scrolled,
            container,
            artwork,
            title_label,
            artist_label,
            genre_label,
            btn_back,
            btn_play,
            btn_like,
            btn_add_playlist,
            btn_stash,
            waveform,
            comment_input,
            btn_post_comment,
            comments_list,
            bookmark_input,
            btn_add_bookmark,
            bookmarks_list,
            comments_section,
            bookmarks_section,
            tab_comments_btn,
            tab_bookmarks_btn,
            current_track,
            is_liked,
            current_position_ms,
            on_play_track,
            on_like_track,
            on_add_to_playlist,
            on_seek,
            on_jump_timestamp,
            on_post_comment,
            on_select_user,
            on_add_bookmark,
            on_edit_bookmark,
            on_delete_bookmark,
            on_stash_toggle,
        }
    }

    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.scrolled
    }

    pub fn set_track(&self, track: Track, samples: Vec<f32>) {
        let switched_track = self.current_track.borrow().as_ref().map(|t| t.id) != Some(track.id);
        *self.current_track.borrow_mut() = Some(track.clone());
        self.title_label.set_label(&track.title);
        self.artist_label.set_label(track.artist_name());
        self.genre_label
            .set_label(track.genre.as_deref().unwrap_or("SoundCloud"));

        let art_url = track.best_artwork_url().or_else(|| track.thumbnail_url());
        crate::ui::image_loader::load_into_image(
            &self.artwork,
            art_url.as_deref(),
            "audio-x-generic-symbolic",
        );

        self.waveform.set_samples(samples);
        self.waveform.set_duration_ms(track.duration);
        self.set_liked(track.user_favorite.unwrap_or(false));
        if switched_track {
            // Never leave the previous track's comments or bookmarks under the new title
            self.set_bookmarks(Vec::new(), track.duration);
            self.waveform.set_comments(Vec::new());
            self.show_comments_message("Loading comments…");
            self.waveform.set_progress(0.0);
            self.update_position(0, track.duration);
        }
    }

    /// Shows whether the track on this page is the one playing.
    pub fn set_playing(&self, playing: bool) {
        let (icon, label) = if playing {
            ("media-playback-pause-symbolic", "Pause")
        } else {
            ("media-playback-start-symbolic", "Play")
        };
        crate::ui::set_icon_label(&self.btn_play, icon, label);
    }

    pub fn connect_back<F: Fn() + 'static>(&self, f: F) {
        self.btn_back.connect_clicked(move |_| f());
    }

    pub fn set_liked(&self, liked: bool) {
        self.is_liked.set(liked);
        if liked {
            self.btn_like.add_css_class("btn-heart-liked");
            self.btn_like.set_icon_name("starred-symbolic");
            self.btn_like.set_tooltip_text(Some("Unlike track"));
        } else {
            self.btn_like.remove_css_class("btn-heart-liked");
            self.btn_like.set_icon_name("non-starred-symbolic");
            self.btn_like.set_tooltip_text(Some("Like track"));
        }
    }

    pub fn update_position(&self, position_ms: u64, duration_ms: u64) {
        *self.current_position_ms.borrow_mut() = position_ms;
        if duration_ms > 0 {
            let pct = (position_ms as f64 / duration_ms as f64).clamp(0.0, 1.0);
            self.waveform.set_progress(pct);
        }
        self.comment_input.set_placeholder_text(Some(&format!(
            "Comment at {}",
            format_milliseconds(position_ms)
        )));
        self.bookmark_input.set_placeholder_text(Some(&format!(
            "Bookmark {} as…",
            format_milliseconds(position_ms)
        )));
    }

    /// Replaces the comment list with a short note (loading or failed).
    pub fn show_comments_message(&self, text: &str) {
        crate::ui::status::clear(&self.comments_list);
        self.comments_list.append(
            &gtk::Label::builder()
                .label(text)
                .css_classes(["player-artist"])
                .margin_top(20)
                .build(),
        );
    }

    /// Gives a comment that could not be posted back to the user.
    pub fn restore_comment_text(&self, text: &str) {
        if self.comment_input.text().is_empty() {
            self.comment_input.set_text(text);
        }
    }

    pub fn set_comments(&self, comments: Vec<Comment>, duration_ms: u64) {
        while let Some(child) = self.comments_list.first_child() {
            self.comments_list.remove(&child);
        }

        // Update markers on waveform
        let mut markers = Vec::new();
        for c in &comments {
            if let Some(ts) = c.timestamp
                && duration_ms > 0
            {
                let pct = (ts as f64 / duration_ms as f64).clamp(0.0, 1.0);
                markers.push((pct, c.body.clone()));
            }
        }
        self.waveform.set_comments(markers);

        if comments.is_empty() {
            self.show_comments_message("No comments yet.");
            return;
        }

        for comment in comments {
            let row = self.create_comment_row(comment, duration_ms);
            self.comments_list.append(&row);
        }
    }

    fn create_comment_row(&self, comment: Comment, duration_ms: u64) -> gtk::Box {
        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["track-card"])
            .build();

        let avatar = gtk::Image::builder()
            .icon_name("avatar-default-symbolic")
            .pixel_size(32)
            .css_classes(["track-card-artwork", "avatar-round"])
            .valign(gtk::Align::Start)
            .build();

        let avatar_url = comment.user.as_ref().and_then(|u| u.avatar_url.as_deref());
        crate::ui::image_loader::load_into_image(&avatar, avatar_url, "avatar-default-symbolic");

        let content_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();

        let header_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();

        let username = comment
            .user
            .as_ref()
            .map(|u| u.username.as_str())
            .unwrap_or("Anonymous");
        let user_lbl = gtk::Label::builder()
            .label(username)
            .css_classes(["player-title"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let ts_lbl = gtk::Label::builder()
            .label(comment.timestamp_formatted())
            .css_classes(["tag"])
            .halign(gtk::Align::Start)
            .build();

        header_row.append(&user_lbl);
        header_row.append(&ts_lbl);

        let body_lbl = gtk::Label::builder()
            .label(&comment.body)
            .css_classes(["player-artist"])
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .build();

        content_box.append(&header_row);
        content_box.append(&body_lbl);

        row.append(&avatar);
        row.append(&content_box);

        // Click comment to seek to its timestamp
        if let Some(ts) = comment.timestamp {
            self.attach_jump_handler(&row, ts, duration_ms);
        }

        row
    }

    fn attach_jump_handler(&self, widget: &impl IsA<gtk::Widget>, ts_ms: u64, duration_ms: u64) {
        widget.set_cursor_from_name(Some("pointer"));
        let click_g = gtk::GestureClick::new();
        let jump_cb = Rc::clone(&self.on_jump_timestamp);
        let seek_cb = Rc::clone(&self.on_seek);
        let track_ref = Rc::clone(&self.current_track);
        click_g.connect_released(move |_g, _n, _x, _y| {
            if let Some(ref track) = *track_ref.borrow()
                && let Some(ref cb) = *jump_cb.borrow()
            {
                cb(track.clone(), ts_ms);
                return;
            }
            if duration_ms > 0 {
                let pct = (ts_ms as f64 / duration_ms as f64).clamp(0.0, 1.0);
                if let Some(ref cb) = *seek_cb.borrow() {
                    cb(pct);
                }
            }
        });
        widget.add_controller(click_g);
    }

    pub fn connect_play_track<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_play_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_seek<F: Fn(f64) + 'static>(&self, f: F) {
        *self.on_seek.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_jump_timestamp<F: Fn(Track, u64) + 'static>(&self, f: F) {
        *self.on_jump_timestamp.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_post_comment<F: Fn(u64, String, u64) + 'static>(&self, f: F) {
        *self.on_post_comment.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_select_user<F: Fn(u64) + 'static>(&self, f: F) {
        *self.on_select_user.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_stashed(&self, stashed: bool) {
        if stashed {
            self.btn_stash.set_icon_name("emblem-ok-symbolic");
            self.btn_stash.add_css_class("btn-heart-liked");
            self.btn_stash
                .set_tooltip_text(Some("Stashed Offline (Click to remove)"));
        } else {
            self.btn_stash.set_icon_name("folder-download-symbolic");
            self.btn_stash.remove_css_class("btn-heart-liked");
            self.btn_stash.set_tooltip_text(Some("Stash Track Offline"));
        }
    }

    pub fn set_bookmarks(&self, bookmarks: Vec<crate::db::storage::Bookmark>, duration_ms: u64) {
        while let Some(child) = self.bookmarks_list.first_child() {
            self.bookmarks_list.remove(&child);
        }

        let mut markers = Vec::new();
        for b in &bookmarks {
            if duration_ms > 0 {
                let pct = (b.timestamp_ms as f64 / duration_ms as f64).clamp(0.0, 1.0);
                markers.push((pct, b.note.clone(), b.id));
            }
        }
        self.waveform.set_bookmarks(markers);

        if bookmarks.is_empty() {
            self.bookmarks_list.append(&crate::ui::status::message(
                "bookmark-new-symbolic",
                "No bookmarks yet",
                "Press B while listening to save a moment.",
            ));
            return;
        }

        for bm in bookmarks {
            let row = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(12)
                .css_classes(["track-card"])
                .build();

            let ts_str = format_milliseconds(bm.timestamp_ms);

            // Display container (default visible)
            let display_box = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(12)
                .hexpand(true)
                .build();

            let jump_box = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(12)
                .hexpand(true)
                .tooltip_text(format!("Jump to {}", ts_str))
                .build();

            let ts_badge = gtk::Label::builder()
                .label(&ts_str)
                .css_classes(["tag"])
                .valign(gtk::Align::Center)
                .build();

            let note_lbl = gtk::Label::builder()
                .label(&bm.note)
                .css_classes(["player-title"])
                .halign(gtk::Align::Start)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();

            let time_lbl = gtk::Label::builder()
                .label(format_bookmark_date(&bm.created_at))
                .css_classes(["time-label"])
                .halign(gtk::Align::End)
                .build();

            jump_box.append(&ts_badge);
            jump_box.append(&note_lbl);
            jump_box.append(&time_lbl);
            self.attach_jump_handler(&jump_box, bm.timestamp_ms, duration_ms);

            let edit_btn = gtk::Button::builder()
                .icon_name("document-edit-symbolic")
                .css_classes(["btn-card-like"])
                .valign(gtk::Align::Center)
                .tooltip_text("Edit bookmark name")
                .build();

            let del_btn = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .css_classes(["btn-card-like"])
                .valign(gtk::Align::Center)
                .tooltip_text("Delete bookmark")
                .build();

            display_box.append(&jump_box);
            display_box.append(&edit_btn);
            display_box.append(&del_btn);

            // Inline edit container (toggled when edit_btn is clicked)
            let edit_box = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(10)
                .hexpand(true)
                .visible(false)
                .build();

            let edit_ts_badge = gtk::Label::builder()
                .label(&ts_str)
                .css_classes(["tag"])
                .valign(gtk::Align::Center)
                .build();

            let edit_entry = gtk::Entry::builder()
                .text(&bm.note)
                .placeholder_text("Bookmark name...")
                .css_classes(["sc-search-entry"])
                .hexpand(true)
                .build();

            let save_btn = gtk::Button::builder()
                .label("Save")
                .css_classes(["filter-chip", "active"])
                .valign(gtk::Align::Center)
                .build();

            let cancel_btn = gtk::Button::builder()
                .icon_name("window-close-symbolic")
                .css_classes(["btn-card-like"])
                .valign(gtk::Align::Center)
                .tooltip_text("Cancel editing")
                .build();

            edit_box.append(&edit_ts_badge);
            edit_box.append(&edit_entry);
            edit_box.append(&save_btn);
            edit_box.append(&cancel_btn);

            let original_note = bm.note.clone();
            let bm_id = bm.id;

            let disp_enter = display_box.clone();
            let edit_enter = edit_box.clone();
            let entry_enter = edit_entry.clone();
            let orig_enter = original_note.clone();
            edit_btn.connect_clicked(move |_| {
                entry_enter.set_text(&orig_enter);
                disp_enter.set_visible(false);
                edit_enter.set_visible(true);
                entry_enter.grab_focus();
            });

            let do_cancel = {
                let disp_c = display_box.clone();
                let edit_c = edit_box.clone();
                let entry_c = edit_entry.clone();
                move || {
                    edit_c.set_visible(false);
                    disp_c.set_visible(true);
                    clear_window_focus(&entry_c);
                }
            };

            let cancel_btn_cb = do_cancel.clone();
            cancel_btn.connect_clicked(move |_| cancel_btn_cb());

            let esc_ctrl = gtk::EventControllerKey::new();
            let cancel_esc_cb = do_cancel.clone();
            esc_ctrl.connect_key_pressed(move |_ctrl, key, _keycode, _mod| {
                if key == gtk::gdk::Key::Escape {
                    cancel_esc_cb();
                    return gtk::glib::Propagation::Stop;
                }
                gtk::glib::Propagation::Proceed
            });
            edit_entry.add_controller(esc_ctrl);

            let do_save = {
                let edit_cb = Rc::clone(&self.on_edit_bookmark);
                let disp_s = display_box.clone();
                let edit_s = edit_box.clone();
                let entry_s = edit_entry.clone();
                let orig_s = original_note;
                move || {
                    let trimmed = entry_s.text().trim().to_string();
                    edit_s.set_visible(false);
                    disp_s.set_visible(true);
                    clear_window_focus(&entry_s);
                    if !trimmed.is_empty()
                        && trimmed != orig_s
                        && let Some(ref cb) = *edit_cb.borrow()
                    {
                        cb(bm_id, trimmed);
                    }
                }
            };

            let save_btn_cb = do_save.clone();
            save_btn.connect_clicked(move |_| save_btn_cb());

            let save_entry_cb = do_save;
            edit_entry.connect_activate(move |_| save_entry_cb());

            let del_cb = Rc::clone(&self.on_delete_bookmark);
            del_btn.connect_clicked(move |_| {
                if let Some(ref cb) = *del_cb.borrow() {
                    cb(bm_id);
                }
            });

            row.append(&display_box);
            row.append(&edit_box);
            self.bookmarks_list.append(&row);
        }
    }

    pub fn connect_add_bookmark<F: Fn(u64, u64, String) + 'static>(&self, f: F) {
        *self.on_add_bookmark.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_edit_bookmark<F: Fn(i64, String) + 'static>(&self, f: F) {
        *self.on_edit_bookmark.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_delete_bookmark<F: Fn(i64) + 'static>(&self, f: F) {
        *self.on_delete_bookmark.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_stash<F: Fn() + 'static>(&self, f: F) {
        *self.on_stash_toggle.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_like_track<F: Fn(Track, bool) + 'static>(&self, f: F) {
        *self.on_like_track.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_add_to_playlist<F: Fn(Track) + 'static>(&self, f: F) {
        *self.on_add_to_playlist.borrow_mut() = Some(Box::new(f));
    }

    pub fn current_track(&self) -> Option<Track> {
        self.current_track.borrow().clone()
    }

    pub fn current_track_id(&self) -> Option<u64> {
        self.current_track.borrow().as_ref().map(|t| t.id)
    }

    pub fn current_position_ms(&self) -> u64 {
        *self.current_position_ms.borrow()
    }

    pub fn waveform(&self) -> &WaveformWidget {
        &self.waveform
    }
}

/// Formats SQLite's UTC timestamp as a short local date, e.g. "22 Dec 2026".
fn format_bookmark_date(created_at: &str) -> String {
    chrono::NaiveDateTime::parse_from_str(created_at, "%Y-%m-%d %H:%M:%S")
        .map(|utc| {
            utc.and_utc()
                .with_timezone(&chrono::Local)
                .format("%-d %b %Y")
                .to_string()
        })
        .unwrap_or_default()
}

fn clear_window_focus(widget: &impl IsA<gtk::Widget>) {
    if let Some(root) = widget.root().and_then(|r| r.downcast::<gtk::Window>().ok()) {
        gtk::prelude::GtkWindowExt::set_focus(&root, None::<&gtk::Widget>);
    }
}

#[cfg(test)]
mod tests {
    use super::format_bookmark_date;

    #[test]
    fn bookmark_dates_are_short_and_never_raw_timestamps() {
        // Noon UTC is the same calendar day in nearly every time zone
        assert_eq!(format_bookmark_date("2026-12-22 12:00:00"), "22 Dec 2026");
        assert_eq!(format_bookmark_date("garbage"), "");
    }
}
