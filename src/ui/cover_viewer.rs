//! The playing track's cover at full size, over the page but not over the player.

use gtk::prelude::*;
use gtk4 as gtk;

/// Fades out; the page underneath takes clicks again right away.
fn close(revealer: &gtk::Revealer) {
    revealer.set_can_target(false);
    revealer.set_reveal_child(false);
}

/// Space kept around the cover in small windows.
const MARGIN: i32 = 28;

pub struct CoverViewer {
    revealer: gtk::Revealer,
    picture: gtk::Picture,
}

impl Default for CoverViewer {
    fn default() -> Self {
        Self::new()
    }
}

impl CoverViewer {
    pub fn new() -> Self {
        // Covers are 500x500: shown at that size, and smaller only when the window is
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::ScaleDown)
            .can_shrink(true)
            .hexpand(true)
            .vexpand(true)
            .margin_top(MARGIN)
            .margin_bottom(MARGIN)
            .margin_start(MARGIN)
            .margin_end(MARGIN)
            .build();
        let backdrop = gtk::Box::builder().css_classes(["cover-viewer"]).build();
        backdrop.append(&picture);

        let revealer = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::Crossfade)
            .transition_duration(140)
            .child(&backdrop)
            .visible(false)
            .build();
        // Hidden, not just transparent, or it would swallow every click
        revealer.connect_child_revealed_notify(|r| {
            if !r.is_child_revealed() && !r.reveals_child() {
                r.set_visible(false);
            }
        });

        let click = gtk::GestureClick::new();
        let weak = revealer.downgrade();
        click.connect_released(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            if let Some(revealer) = weak.upgrade() {
                close(&revealer);
            }
        });
        backdrop.add_controller(click);

        Self { revealer, picture }
    }

    pub fn widget(&self) -> &gtk::Revealer {
        &self.revealer
    }

    pub fn is_open(&self) -> bool {
        self.revealer.reveals_child()
    }

    pub fn open(&self, url: &str) {
        self.show(Some(url));
        self.revealer.set_visible(true);
        self.revealer.set_can_target(true);
        self.revealer.set_reveal_child(true);
    }

    /// Follows the player to the next track; closes when that one has no cover.
    pub fn update(&self, url: Option<&str>) {
        if !self.is_open() {
            return;
        }
        if url.is_some() {
            self.show(url);
        } else {
            self.close();
        }
    }

    pub fn close(&self) {
        close(&self.revealer);
    }

    fn show(&self, url: Option<&str>) {
        crate::ui::image_loader::load_into_picture(&self.picture, url);
    }
}
