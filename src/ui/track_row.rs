//! The track row used by every list in the app.
//!
//! Handlers only hold weak references to widgets of their own row. A strong one would form a
//! reference cycle (row -> button -> handler -> row), and rebuilt lists would never be freed.

use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::models::track::Track;
use crate::ui::Callback;
use crate::ui::context_menu::{QueuePlace, TrackActions, attach_track_context_menu};
use crate::ui::icons::{self, Icon};

/// Tracks shown by a list; rows share it instead of each keeping a copy.
pub type SharedTracks = Rc<RefCell<Vec<Track>>>;

/// The callback slots of the view that owns the row.
#[derive(Clone)]
pub struct TrackRowHandlers {
    pub play_queue: Callback<dyn Fn(Vec<Track>, usize)>,
    pub like: Callback<dyn Fn(Track, bool)>,
    pub add_to_playlist: Callback<dyn Fn(Track)>,
    pub queue: Callback<dyn Fn(Track, QueuePlace)>,
    pub select: Callback<dyn Fn(Track)>,
    /// `None` hides "Go to Artist Profile" and leaves names unlinked (already on that page).
    pub artist: Option<Callback<dyn Fn(u64)>>,
    pub stash: Callback<dyn Fn(Track)>,
    pub is_stashed: Callback<dyn Fn(u64) -> bool>,
}

pub type LikeHook = Box<dyn Fn(&gtk::Box, bool)>;

#[derive(Default)]
pub struct TrackRowOptions {
    pub liked: bool,
    /// The track's position, when the list shows it. Filtered lists keep the original numbers.
    pub number: Option<usize>,
    /// Clicking the title opens the track page instead of playing.
    pub title_opens_details: bool,
    /// A right-aligned column before the actions, e.g. a play count or file size.
    pub detail: Option<String>,
    /// Called with the row after a like toggle.
    pub on_liked: Option<LikeHook>,
    pub trailing: Option<TrailingAction>,
}

/// A list-specific button at the end of the row.
pub struct TrailingAction {
    pub icon: Icon,
    pub filled: bool,
    pub tooltip: &'static str,
    pub on_click: Box<dyn Fn(&gtk::Box)>,
}

thread_local! {
    static LIVE_ROWS: RefCell<Vec<(u64, glib::WeakRef<gtk::Box>)>> = const { RefCell::new(Vec::new()) };
    static NOW_PLAYING: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Highlights rows of the playing track in every list.
pub fn set_now_playing(track_id: Option<u64>) {
    NOW_PLAYING.set(track_id);
    LIVE_ROWS.with_borrow_mut(|rows| {
        rows.retain(|(id, row)| match row.upgrade() {
            Some(row) => {
                mark_playing(&row, Some(*id) == track_id);
                true
            }
            None => false,
        });
    });
}

fn mark_playing(row: &gtk::Box, playing: bool) {
    if playing {
        row.add_css_class("playing");
    } else {
        row.remove_css_class("playing");
    }
}

pub(super) fn register(row: &gtk::Box, track_id: u64) {
    mark_playing(row, NOW_PLAYING.get() == Some(track_id));
    LIVE_ROWS.with_borrow_mut(|rows| {
        // Amortised cleanup of rows whose list was rebuilt
        if rows.len() >= 256 && rows.len().is_power_of_two() {
            rows.retain(|(_, row)| row.upgrade().is_some());
        }
        rows.push((track_id, row.downgrade()));
    });
}

/// Shows a like button as liked or not.
pub fn style_like_button(button: &gtk::Button, liked: bool) {
    if liked {
        button.add_css_class("btn-heart-liked");
        icons::set_on_button(button, Icon::Star, true);
        button.set_tooltip_text(Some("Unlike track"));
    } else {
        button.remove_css_class("btn-heart-liked");
        icons::set_on_button(button, Icon::Star, false);
        button.set_tooltip_text(Some("Like track"));
    }
}

fn icon_button(icon: Icon, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .css_classes(["btn-card-like"])
        .tooltip_text(tooltip)
        .valign(gtk::Align::Center)
        .build();
    icons::set_on_button(&button, icon, false);
    button
}

/// Plays the whole list starting at `index`.
pub(super) fn play_action(
    tracks: &SharedTracks,
    index: usize,
    handlers: &TrackRowHandlers,
) -> Rc<dyn Fn()> {
    let tracks = Rc::clone(tracks);
    let play_queue = Rc::clone(&handlers.play_queue);
    Rc::new(move || {
        if let Some(ref cb) = *play_queue.borrow() {
            let list = tracks.borrow().clone();
            cb(list, index);
        }
    })
}

pub fn build(
    tracks: &SharedTracks,
    index: usize,
    track: &Track,
    handlers: &TrackRowHandlers,
    options: TrackRowOptions,
) -> gtk::Box {
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(4)
        .css_classes(["track-row"])
        .hexpand(true)
        .build();
    let row_weak = row.downgrade();
    let track_rc = Rc::new(track.clone());

    let play = play_action(tracks, index, handlers);

    let click_area = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .hexpand(true)
        .build();

    if let Some(number) = options.number {
        click_area.append(
            &gtk::Label::builder()
                .label(number.to_string())
                .css_classes(["time-label"])
                .width_chars(3)
                .xalign(1.0)
                .valign(gtk::Align::Center)
                .build(),
        );
    }

    let artwork = gtk::Image::builder()
        .pixel_size(44)
        .css_classes(["track-card-artwork"])
        .valign(gtk::Align::Center)
        .build();
    crate::ui::image_loader::load_into_image(
        &artwork,
        track.thumbnail_url().as_deref(),
        Icon::Note,
    );
    let play_btn = gtk::Button::builder()
        .css_classes(["row-play"])
        .tooltip_text("Play")
        .build();
    icons::set_on_button(&play_btn, Icon::Play, true);
    {
        let play = Rc::clone(&play);
        play_btn.connect_clicked(move |_| play());
    }
    let cover = gtk::Overlay::builder()
        .child(&artwork)
        .valign(gtk::Align::Center)
        .build();
    cover.add_overlay(&play_btn);
    click_area.append(&cover);

    let info_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(1)
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build();
    let title_lbl = gtk::Label::builder()
        .label(&track.title)
        .css_classes(["track-card-title"])
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .tooltip_text(&track.title)
        .build();
    let artist_lbl = gtk::Label::builder()
        .label(track.artist_name())
        .css_classes(["track-card-artist"])
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    info_box.append(&title_lbl);
    info_box.append(&artist_lbl);
    if handlers.artist.is_some() {
        // Only the name itself is a link; the space beside it still plays
        artist_lbl.set_halign(gtk::Align::Start);
        crate::ui::artist_link::attach(&artist_lbl, track.user_id());
    }
    click_area.append(&info_box);

    if options.title_opens_details {
        // Only the text itself opens the page; the space beside it still plays
        title_lbl.set_halign(gtk::Align::Start);
        title_lbl.add_css_class("text-link");
        title_lbl.set_cursor_from_name(Some("pointer"));
        let click = gtk::GestureClick::new();
        // Claiming the press keeps the row's own click handler from also starting playback
        click.connect_pressed(|gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
        });
        let select = Rc::clone(&handlers.select);
        let track = Rc::clone(&track_rc);
        click.connect_released(move |_, _, _, _| {
            if let Some(ref cb) = *select.borrow() {
                cb((*track).clone());
            }
        });
        title_lbl.add_controller(click);
    }

    let click = gtk::GestureClick::new();
    {
        let play = Rc::clone(&play);
        click.connect_released(move |gesture, n_press, _, _| {
            // A double click must not restart the track it just started
            if n_press == 1 {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                play();
            }
        });
    }
    click_area.add_controller(click);
    if let Some(ref detail) = options.detail {
        click_area.append(
            &gtk::Label::builder()
                .label(detail)
                .css_classes(["time-label"])
                .xalign(1.0)
                .margin_end(8)
                .valign(gtk::Align::Center)
                .build(),
        );
    }
    row.append(&click_area);

    let like_btn = icon_button(Icon::Star, "Like track");
    style_like_button(&like_btn, options.liked);
    {
        let liked = Cell::new(options.liked);
        let like = Rc::clone(&handlers.like);
        let track = Rc::clone(&track_rc);
        let row_weak = row_weak.clone();
        let on_liked = options.on_liked;
        like_btn.connect_clicked(move |button| {
            let next = !liked.get();
            liked.set(next);
            style_like_button(button, next);
            if let Some(ref on_liked) = on_liked
                && let Some(row) = row_weak.upgrade()
            {
                on_liked(&row, next);
            }
            if let Some(ref cb) = *like.borrow() {
                cb((*track).clone(), next);
            }
        });
    }
    row.append(&like_btn);

    let add_btn = icon_button(Icon::Add, "Add to Playlist");
    {
        let add = Rc::clone(&handlers.add_to_playlist);
        let track = Rc::clone(&track_rc);
        add_btn.connect_clicked(move |_| {
            if let Some(ref cb) = *add.borrow() {
                cb((*track).clone());
            }
        });
    }
    row.append(&add_btn);

    row.append(
        &gtk::Label::builder()
            .label(track.duration_formatted())
            .css_classes(["time-label"])
            .width_chars(7)
            .xalign(1.0)
            .valign(gtk::Align::Center)
            .build(),
    );

    if let Some(trailing) = options.trailing {
        let button = icon_button(trailing.icon, trailing.tooltip);
        let row_weak = row_weak.clone();
        button.connect_clicked(move |_| {
            if let Some(row) = row_weak.upgrade() {
                (trailing.on_click)(&row);
            }
        });
        row.append(&button);
    }

    attach_track_context_menu(&row, track_rc, context_actions(play, handlers));
    register(&row, track.id);
    row
}

pub(super) fn context_actions(play: Rc<dyn Fn()>, handlers: &TrackRowHandlers) -> TrackActions {
    fn forward(slot: &Callback<dyn Fn(Track)>) -> Option<Rc<dyn Fn(Track)>> {
        let slot = Rc::clone(slot);
        Some(Rc::new(move |track| {
            if let Some(ref cb) = *slot.borrow() {
                cb(track);
            }
        }))
    }
    let like = Rc::clone(&handlers.like);
    let is_stashed = Rc::clone(&handlers.is_stashed);
    TrackActions {
        on_play: Some(Rc::new(move |_| play())),
        on_add_to_queue: {
            let slot = Rc::clone(&handlers.queue);
            Some(Rc::new(move |track, place| {
                if let Some(ref cb) = *slot.borrow() {
                    cb(track, place);
                }
            }))
        },
        on_add_to_playlist: forward(&handlers.add_to_playlist),
        on_view_details: forward(&handlers.select),
        on_artist_profile: handlers.artist.as_ref().map(|slot| {
            let slot = Rc::clone(slot);
            Rc::new(move |user_id| {
                if let Some(ref cb) = *slot.borrow() {
                    cb(user_id);
                }
            }) as Rc<dyn Fn(u64)>
        }),
        on_toggle_like: Some(Rc::new(move |track, liked| {
            if let Some(ref cb) = *like.borrow() {
                cb(track, liked);
            }
        })),
        on_stash_toggle: forward(&handlers.stash),
        is_stashed: Some(Rc::new(move |id| {
            is_stashed.borrow().as_ref().is_some_and(|cb| cb(id))
        })),
    }
}
