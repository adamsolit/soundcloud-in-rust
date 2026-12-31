use gtk::prelude::*;
use gtk4 as gtk;
use libadwaita as adw;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::models::track::{Track, format_milliseconds};
use crate::ui::artist_link;
use crate::ui::icons::{self, Icon};
use crate::ui::waveform_widget::WaveformWidget;

pub struct MiniPlayerWindow {
    window: gtk::Window,
    artwork: gtk::Image,
    title_lbl: gtk::Label,
    artist_lbl: gtk::Label,
    time_lbl: gtk::Label,
    btn_play_pause: gtk::Button,
    btn_prev: gtk::Button,
    btn_next: gtk::Button,
    btn_like: gtk::Button,
    btn_restore: gtk::Button,
    waveform: Rc<WaveformWidget>,
    is_playing: Rc<Cell<bool>>,
    is_liked: Rc<Cell<bool>>,
    current_track: Rc<RefCell<Option<Track>>>,
}

impl MiniPlayerWindow {
    pub fn new(app: &adw::Application) -> Self {
        let window = gtk::Window::builder()
            .application(app)
            .title("SoundCloud Mini Player")
            .icon_name("soundcloud")
            .default_width(440)
            .default_height(96)
            .resizable(false)
            .css_classes(["mini-player-window"])
            .build();

        let root_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2) // The timeline brings 4 px of its own above and below
            .margin_top(8)
            .margin_bottom(4)
            .margin_start(12)
            .margin_end(12)
            .css_classes(["mini-player-card"])
            .build();

        // Top Row: Artwork + Track Details + Controls
        let top_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();

        let artwork = gtk::Image::builder()
            .pixel_size(44)
            .paintable(&icons::paintable(Icon::Note, false))
            .css_classes(["mini-player-artwork", "artwork-placeholder"])
            .valign(gtk::Align::Center)
            .build();

        let meta_vbox = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();

        let title_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .hexpand(true)
            .build();

        let title_lbl = gtk::Label::builder()
            .label("No track selected")
            .css_classes(["mini-player-title"])
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let time_lbl = gtk::Label::builder()
            .label("0:00 / 0:00")
            .css_classes(["mini-player-time"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::Center)
            .build();

        title_row.append(&title_lbl);

        let artist_lbl = gtk::Label::builder()
            .label("SoundCloud")
            .css_classes(["mini-player-artist"])
            .halign(gtk::Align::Start)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        meta_vbox.append(&title_row);
        meta_vbox.append(&artist_lbl);
        let current_track: Rc<RefCell<Option<Track>>> = Rc::new(RefCell::new(None));
        {
            let current = Rc::clone(&current_track);
            artist_link::attach_dynamic(&artist_lbl, move || {
                current.borrow().as_ref().and_then(Track::user_id)
            });
        }

        let controls_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(4)
            .valign(gtk::Align::Center)
            .build();

        let btn_like = gtk::Button::builder()
            .css_classes(["btn-card-like"])
            .valign(gtk::Align::Center)
            .tooltip_text("Like track")
            .build();
        icons::set_on_button(&btn_like, Icon::Star, false);

        let btn_prev = gtk::Button::builder()
            .css_classes(["btn-transport"])
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .tooltip_text("Previous track")
            .build();
        icons::set_on_button(&btn_prev, Icon::Previous, true);

        let btn_play_pause = gtk::Button::builder()
            .css_classes(["btn-transport-play"])
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .tooltip_text("Play / Pause")
            .build();
        icons::set_on_button(&btn_play_pause, Icon::Play, true);

        let btn_next = gtk::Button::builder()
            .css_classes(["btn-transport"])
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .tooltip_text("Next track")
            .build();
        icons::set_on_button(&btn_next, Icon::Next, true);

        let btn_restore = gtk::Button::builder()
            .css_classes(["btn-transport"])
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .tooltip_text("Restore Full Window")
            .build();
        icons::set_on_button(&btn_restore, Icon::Grow, false);

        controls_box.append(&btn_like);
        controls_box.append(&btn_prev);
        controls_box.append(&btn_play_pause);
        controls_box.append(&btn_next);
        controls_box.append(&btn_restore);

        top_row.append(&artwork);
        top_row.append(&meta_vbox);
        top_row.append(&controls_box);

        // Bottom Row: Seekable Waveform
        let waveform = Rc::new(WaveformWidget::new(26, 8));

        // The time sits beside the waveform, leaving the full width of the top row to the title
        let wave_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .build();
        wave_row.append(waveform.widget());
        wave_row.append(&time_lbl);

        root_box.append(&top_row);
        root_box.append(&wave_row);

        // No title bar: the card itself moves the window, and Restore (or Ctrl+M) leaves it
        window.set_titlebar(Some(&gtk::Box::builder().visible(false).build()));
        window.set_child(Some(&gtk::WindowHandle::builder().child(&root_box).build()));

        Self {
            window,
            artwork,
            title_lbl,
            artist_lbl,
            time_lbl,
            btn_play_pause,
            btn_prev,
            btn_next,
            btn_like,
            btn_restore,
            waveform,
            is_playing: Rc::new(Cell::new(false)),
            is_liked: Rc::new(Cell::new(false)),
            current_track,
        }
    }

    pub fn waveform(&self) -> &WaveformWidget {
        &self.waveform
    }

    pub fn window(&self) -> &gtk::Window {
        &self.window
    }

    pub fn set_track(&self, track: &Track, samples: Vec<f32>) {
        *self.current_track.borrow_mut() = Some(track.clone());
        self.title_lbl.set_label(&track.title);
        self.title_lbl.set_tooltip_text(Some(&track.title));
        let artist_str = track.artist_name();
        self.artist_lbl.set_label(artist_str);
        artist_link::set_active(&self.artist_lbl, track.user_id().is_some());
        self.artist_lbl.set_tooltip_text(Some(artist_str));
        self.time_lbl
            .set_label(&format!("0:00 / {}", format_milliseconds(track.duration)));

        let art_url = track.thumbnail_url();
        crate::ui::image_loader::load_into_image(&self.artwork, art_url.as_deref(), Icon::Note);

        self.waveform.set_samples(samples);
        self.waveform.set_duration_ms(track.duration);
        self.set_liked(track.user_favorite.unwrap_or(false));
    }

    pub fn update_position(&self, position_ms: u64, duration_ms: u64) {
        if duration_ms > 0 {
            let prog = (position_ms as f64 / duration_ms as f64).clamp(0.0, 1.0);
            self.waveform.set_progress(prog);
        }
        self.time_lbl.set_label(&format!(
            "{} / {}",
            format_milliseconds(position_ms),
            format_milliseconds(duration_ms)
        ));
    }

    pub fn update_playback_state(&self, is_playing: bool) {
        self.is_playing.set(is_playing);
        if is_playing {
            icons::set_on_button(&self.btn_play_pause, Icon::Pause, true);
            self.btn_play_pause.set_tooltip_text(Some("Pause"));
        } else {
            icons::set_on_button(&self.btn_play_pause, Icon::Play, true);
            self.btn_play_pause.set_tooltip_text(Some("Play"));
        }
    }

    pub fn set_liked(&self, liked: bool) {
        self.is_liked.set(liked);
        if liked {
            icons::set_on_button(&self.btn_like, Icon::Star, true);
            self.btn_like.add_css_class("btn-heart-liked");
            self.btn_like.set_tooltip_text(Some("Unlike track"));
        } else {
            icons::set_on_button(&self.btn_like, Icon::Star, false);
            self.btn_like.remove_css_class("btn-heart-liked");
            self.btn_like.set_tooltip_text(Some("Like track"));
        }
    }

    pub fn connect_play_pause<F: Fn() + 'static>(&self, f: F) {
        self.btn_play_pause.connect_clicked(move |_| f());
    }

    pub fn connect_prev<F: Fn() + 'static>(&self, f: F) {
        self.btn_prev.connect_clicked(move |_| f());
    }

    pub fn connect_next<F: Fn() + 'static>(&self, f: F) {
        self.btn_next.connect_clicked(move |_| f());
    }

    pub fn connect_like<F: Fn(bool) + 'static>(&self, f: F) {
        let is_liked = Rc::clone(&self.is_liked);
        self.btn_like.connect_clicked(move |_| {
            let next = !is_liked.get();
            f(next);
        });
    }

    pub fn connect_seek<F: Fn(f64) + 'static>(&self, f: F) {
        self.waveform.connect_seek(f);
    }

    pub fn connect_restore<F: Fn() + 'static>(&self, f: F) {
        self.btn_restore.connect_clicked(move |_| f());
    }
}
