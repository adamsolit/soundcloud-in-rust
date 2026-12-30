pub mod artist_link;
pub mod context_menu;
pub mod cover_card;
pub mod cover_viewer;
pub mod image_loader;
pub mod mini_player;
pub mod nav_icon;
pub mod play_key;
pub mod player_bar;
pub mod shortcuts_dialog;
pub mod sidebar;
pub mod smooth_scroll;
pub mod square;
pub mod status;
pub mod theme;
pub mod track_row;
pub mod views;
pub mod waveform_widget;
pub mod window;

use std::cell::RefCell;
use std::rc::Rc;

/// Late-bound view callback slot, e.g. `Callback<dyn Fn(Track)>`.
pub type Callback<F> = Rc<RefCell<Option<Box<F>>>>;

/// Shows an icon and a text label on a button. Setting `icon_name` on a `gtk::Button` replaces its
/// label, so buttons that need both must go through this.
pub fn set_icon_label(button: &gtk4::Button, icon: &str, label: &str) {
    use gtk4::prelude::*;
    let content = button
        .child()
        .and_downcast::<libadwaita::ButtonContent>()
        .unwrap_or_else(|| {
            let content = libadwaita::ButtonContent::new();
            button.set_child(Some(&content));
            content
        });
    content.set_icon_name(icon);
    content.set_label(label);
}

pub fn icon_label_button(icon: &str, label: &str, css_classes: &[&str]) -> gtk4::Button {
    let button = gtk4::Button::builder()
        .css_classes(css_classes)
        .valign(gtk4::Align::Center)
        .build();
    set_icon_label(&button, icon, label);
    button
}

pub fn load_css() {
    theme::apply_theme(theme::current_theme());
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk4 as gtk;

    #[test]
    fn stylesheet_has_no_parsing_errors() {
        if gtk::init().is_err() {
            return; // No display (CI)
        }
        let errors: Rc<RefCell<Vec<String>>> = Rc::default();
        let provider = gtk::CssProvider::new();
        let sink = Rc::clone(&errors);
        provider.connect_parsing_error(move |_, section, error| {
            let line = section.start_location().lines() + 1;
            sink.borrow_mut().push(format!("line {line}: {error}"));
        });
        provider.load_from_string(theme::CSS);
        assert!(errors.borrow().is_empty(), "{:#?}", errors.borrow());
    }
}
