use gtk::prelude::*;
use gtk4 as gtk;
use std::rc::Rc;

use crate::models::track::Track;
use crate::ui::icons::{self, Icon};

/// Where a queued track goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueuePlace {
    Next,
    End,
}

#[derive(Clone, Default)]
pub struct TrackActions {
    pub on_play: Option<Rc<dyn Fn(Track)>>,
    pub on_add_to_queue: Option<Rc<dyn Fn(Track, QueuePlace)>>,
    pub on_add_to_playlist: Option<Rc<dyn Fn(Track)>>,
    pub on_view_details: Option<Rc<dyn Fn(Track)>>,
    pub on_artist_profile: Option<Rc<dyn Fn(u64)>>,
    pub on_toggle_like: Option<Rc<dyn Fn(Track, bool)>>,
    pub on_stash_toggle: Option<Rc<dyn Fn(Track)>>,
    pub is_stashed: Option<Rc<dyn Fn(u64) -> bool>>,
}

/// Opens a context menu on right click. The menu is built when needed and destroyed when closed, so
/// long lists don't carry a hidden popover per row.
pub fn attach_track_context_menu(
    target: &impl IsA<gtk::Widget>,
    track: Rc<Track>,
    actions: TrackActions,
) {
    let gesture = gtk::GestureClick::builder()
        .button(gdk4::BUTTON_SECONDARY)
        .build();
    gesture.connect_pressed(move |gesture, _, x, y| {
        let Some(target) = gesture.widget() else {
            return;
        };
        let popover = build_menu(&track, &actions);
        popover.set_parent(&target);
        popover.set_pointing_to(Some(&gdk4::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(|popover| {
            // Let the clicked item's handler finish before its popover goes away
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    });
    target.add_controller(gesture);
}

fn build_menu(track: &Rc<Track>, actions: &TrackActions) -> gtk::Popover {
    let menu_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .width_request(200)
        .css_classes(["context-menu-box"])
        .build();
    let popover = gtk::Popover::builder()
        .autohide(true)
        .has_arrow(false)
        .halign(gtk::Align::Start)
        .position(gtk::PositionType::Bottom)
        .css_classes(["track-context-popover"])
        .child(&menu_box)
        .build();
    crate::ui::play_key::attach(&popover);

    let add_item = |icon: Icon, filled: bool, label: &str, action: Box<dyn Fn()>| {
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .build();
        let image = icons::image(icon, 18);
        icons::set_on_image(&image, icon, filled);
        content.append(&image);
        content.append(&gtk::Label::new(Some(label)));
        let button = gtk::Button::builder()
            .child(&content)
            .css_classes(["flat", "context-menu-item"])
            .build();
        let popover = popover.downgrade();
        button.connect_clicked(move |_| {
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
            action();
        });
        menu_box.append(&button);
    };
    let with_track = |callback: &Rc<dyn Fn(Track)>| -> Box<dyn Fn()> {
        let callback = Rc::clone(callback);
        let track = Rc::clone(track);
        Box::new(move || callback((*track).clone()))
    };

    if let Some(ref cb) = actions.on_play {
        add_item(Icon::Play, false, "Play Now", with_track(cb));
    }
    if let Some(ref cb) = actions.on_add_to_queue {
        for (icon, label, place) in [
            (Icon::PlayNext, "Play Next", QueuePlace::Next),
            (Icon::Queue, "Add to Queue", QueuePlace::End),
        ] {
            let (cb, track) = (Rc::clone(cb), Rc::clone(track));
            add_item(
                icon,
                false,
                label,
                Box::new(move || cb((*track).clone(), place)),
            );
        }
    }
    if let Some(ref cb) = actions.on_add_to_playlist {
        add_item(Icon::Add, false, "Add to Playlist…", with_track(cb));
    }
    if let Some(ref cb) = actions.on_view_details {
        add_item(Icon::Details, false, "View Details", with_track(cb));
    }
    if let Some(ref cb) = actions.on_artist_profile
        && let Some(user_id) = track.user_id()
    {
        let cb = Rc::clone(cb);
        add_item(
            Icon::Person,
            false,
            "Go to Artist Profile",
            Box::new(move || cb(user_id)),
        );
    }
    if let Some(ref cb) = actions.on_toggle_like {
        let liked = track.user_favorite.unwrap_or(false);
        let label = if liked { "Unlike Track" } else { "Like Track" };
        let cb = Rc::clone(cb);
        let track = Rc::clone(track);
        add_item(
            Icon::Star,
            liked,
            label,
            Box::new(move || cb((*track).clone(), !liked)),
        );
    }
    if let Some(ref cb) = actions.on_stash_toggle {
        let stashed = actions.is_stashed.as_ref().is_some_and(|f| f(track.id));
        let (icon, label) = if stashed {
            (Icon::Trash, "Remove Download")
        } else {
            (Icon::Download, "Download for Offline")
        };
        add_item(icon, false, label, with_track(cb));
    }

    menu_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

    if let Some(url) = track.permalink_url.clone() {
        add_item(
            Icon::Copy,
            false,
            "Copy Track Link",
            Box::new(move || {
                if let Some(display) = gdk4::Display::default() {
                    display.clipboard().set_text(&url);
                }
            }),
        );
    }
    popover
}
