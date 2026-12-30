//! Large cover with a title underneath, laid out in a grid. Used for browsing; the user's own lists
//! use the denser `track_row`.
//!
//! As in `track_row`, handlers never hold strong references to the card itself.

use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::Cell;
use std::rc::Rc;

use crate::models::track::Track;
use crate::ui::artist_link;
use crate::ui::context_menu::attach_track_context_menu;
use crate::ui::icons::{self, Icon};
use crate::ui::square::Square;
use crate::ui::track_row::{self, SharedTracks, TrackRowHandlers, TrailingAction};

/// Columns share the width evenly; their number follows from the space available.
pub fn grid() -> gtk::FlowBox {
    gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(2)
        .max_children_per_line(10)
        .column_spacing(18)
        .row_spacing(20)
        .valign(gtk::Align::Start)
        .css_classes(["cover-grid"])
        .build()
}

pub fn append(grid: &gtk::FlowBox, card: &impl IsA<gtk::Widget>) {
    let child = gtk::FlowBoxChild::builder()
        .child(card)
        .focusable(false) // The buttons inside take focus instead
        .build();
    grid.append(&child);
}

struct Parts {
    card: gtk::Box,
    overlay: gtk::Overlay,
    title: gtk::Label,
    subtitle: gtk::Label,
}

fn build_parts(url: Option<&str>, icon: Icon, title: &str, subtitle: &str) -> Parts {
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(0)
        .css_classes(["cover-card"])
        .build();

    let placeholder = icons::image(icon, 40);
    placeholder.add_css_class("cover-placeholder");
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .can_shrink(true)
        .build();
    crate::ui::image_loader::load_into_picture(&picture, url);

    let overlay = gtk::Overlay::builder()
        .child(&placeholder)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["cover"])
        .build();
    overlay.add_overlay(&picture);
    card.append(&Square::new(&overlay));

    let label = |text: &str, class: &str| {
        gtk::Label::builder()
            .label(text)
            .css_classes([class])
            .xalign(0.0)
            // The cover alone decides the column width, never a long title
            .max_width_chars(6)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build()
    };
    let title_label = label(title, "cover-title");
    title_label.set_tooltip_text(Some(title));
    card.append(&title_label);
    let subtitle = label(subtitle, "cover-subtitle");
    card.append(&subtitle);

    Parts {
        card,
        overlay,
        title: title_label,
        subtitle,
    }
}

fn corner_button(
    icon: Icon,
    filled: bool,
    tooltip: &str,
    class: &str,
    align: gtk::Align,
) -> gtk::Button {
    let button = gtk::Button::builder()
        .tooltip_text(tooltip)
        .css_classes(["cover-button", class])
        .halign(align)
        .valign(gtk::Align::End)
        .build();
    icons::set_on_button(&button, icon, filled);
    button
}

/// Runs `action` on a single click anywhere on `widget` that no button handled.
fn on_click(widget: &impl IsA<gtk::Widget>, action: impl Fn() + 'static) {
    widget.set_cursor_from_name(Some("pointer"));
    let click = gtk::GestureClick::new();
    click.connect_released(move |gesture, n_press, _, _| {
        if n_press == 1 {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            action();
        }
    });
    widget.add_controller(click);
}

pub fn track(
    tracks: &SharedTracks,
    index: usize,
    track: &Track,
    handlers: &TrackRowHandlers,
) -> gtk::Box {
    let parts = build_parts(
        track.cover_url().as_deref(),
        Icon::Note,
        &track.title,
        track.artist_name(),
    );
    let track_rc = Rc::new(track.clone());
    let play = track_row::play_action(tracks, index, handlers);

    let play_btn = corner_button(Icon::Play, true, "Play", "cover-play", gtk::Align::End);
    {
        let play = Rc::clone(&play);
        play_btn.connect_clicked(move |_| play());
    }
    parts.overlay.add_overlay(&play_btn);

    let liked = Cell::new(track.user_favorite.unwrap_or(false));
    let like_btn = corner_button(
        Icon::Star,
        false,
        "Like track",
        "cover-like",
        gtk::Align::Start,
    );
    track_row::style_like_button(&like_btn, liked.get());
    {
        let like = Rc::clone(&handlers.like);
        let track = Rc::clone(&track_rc);
        like_btn.connect_clicked(move |button| {
            let next = !liked.get();
            liked.set(next);
            track_row::style_like_button(button, next);
            if let Some(ref cb) = *like.borrow() {
                cb((*track).clone(), next);
            }
        });
    }
    parts.overlay.add_overlay(&like_btn);

    {
        let play = Rc::clone(&play);
        on_click(&parts.overlay, move || play());
    }
    {
        let select = Rc::clone(&handlers.select);
        let track = Rc::clone(&track_rc);
        parts.title.add_css_class("text-link");
        on_click(&parts.title, move || {
            if let Some(ref cb) = *select.borrow() {
                cb((*track).clone());
            }
        });
    }

    if handlers.artist.is_some() {
        artist_link::attach(&parts.subtitle, track.user_id());
    }

    attach_track_context_menu(
        &parts.card,
        track_rc,
        track_row::context_actions(play, handlers),
    );
    track_row::register(&parts.card, track.id);
    parts.card
}

/// A card that opens something, with an optional corner button.
pub fn link(
    url: Option<&str>,
    title: &str,
    subtitle: &str,
    open: impl Fn() + 'static,
    action: Option<TrailingAction>,
) -> gtk::Box {
    let parts = build_parts(url, Icon::Playlist, title, subtitle);
    if let Some(action) = action {
        let button = corner_button(
            action.icon,
            action.filled,
            action.tooltip,
            "cover-like",
            gtk::Align::End,
        );
        let card = parts.card.downgrade();
        button.connect_clicked(move |_| {
            if let Some(card) = card.upgrade() {
                (action.on_click)(&card);
            }
        });
        parts.overlay.add_overlay(&button);
    }
    on_click(&parts.card, open);
    parts.card
}

/// Placeholder cards shown while a grid loads.
pub fn skeleton(count: usize) -> gtk::FlowBox {
    let grid = grid();
    for _ in 0..count {
        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .css_classes(["skeleton-row", "cover-card"])
            .build();
        let block = gtk::Box::builder().css_classes(["skeleton-block"]).build();
        card.append(&Square::new(&block));
        card.append(
            &gtk::Box::builder()
                .width_request(90)
                .height_request(12)
                .halign(gtk::Align::Start)
                .css_classes(["skeleton-block"])
                .build(),
        );
        append(&grid, &card);
    }
    grid
}
