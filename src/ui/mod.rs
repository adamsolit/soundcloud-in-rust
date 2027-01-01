pub mod artist_link;
pub mod context_menu;
pub mod cover_card;
pub mod cover_viewer;
pub mod fitted;
pub mod icons;
pub mod image_loader;
pub mod list_filter;
pub mod load_more;
pub mod mini_player;
pub mod play_key;
pub mod player_bar;
pub mod recent_list;
pub mod reorder;
pub mod shortcuts_dialog;
pub mod sidebar;
pub mod smooth_scroll;
pub mod square;
pub mod status;
pub mod theme;
pub mod track_row;
pub mod update_dialog;
pub mod views;
pub mod waveform_widget;
pub mod window;

use icons::Icon;
use std::cell::RefCell;
use std::rc::Rc;

/// Late-bound view callback slot, e.g. `Callback<dyn Fn(Track)>`.
pub type Callback<F> = Rc<RefCell<Option<Box<F>>>>;

/// Shows an icon and a text label on a button.
pub fn set_icon_label(button: &gtk4::Button, icon: Icon, filled: bool, label: &str) {
    use gtk4::prelude::*;
    let parts = button.child().and_then(|content| {
        let image = content.first_child().and_downcast::<gtk4::Image>()?;
        let text = content.last_child().and_downcast::<gtk4::Label>()?;
        Some((image, text))
    });
    let (image, text) = parts.unwrap_or_else(|| {
        let content = gtk4::Box::builder()
            .spacing(6)
            .halign(gtk4::Align::Center)
            .css_classes(["icon-label"])
            .build();
        let (image, text) = (icons::image(icon, 16), gtk4::Label::new(None));
        content.append(&image);
        content.append(&text);
        button.set_child(Some(&content));
        (image, text)
    });
    icons::set_on_image(&image, icon, filled);
    text.set_label(label);
}

pub fn icon_label_button(
    icon: Icon,
    filled: bool,
    label: &str,
    css_classes: &[&str],
) -> gtk4::Button {
    let button = gtk4::Button::builder()
        .css_classes(css_classes)
        .valign(gtk4::Align::Center)
        .build();
    set_icon_label(&button, icon, filled, label);
    button
}

pub fn load_css() {
    if let Some(settings) = gtk4::Settings::default() {
        // GTK rings the desktop's alert sound when there is nothing left to erase in a text field
        settings.set_gtk_error_bell(false);
        // Every text size is relative to this one, and systems disagree on it: Windows has 9 pt
        settings.set_gtk_font_name(Some("Adwaita Sans 11"));
        settings.set_gtk_overlay_scrolling(true);
    }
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
