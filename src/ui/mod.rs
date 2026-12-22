pub mod context_menu;
pub mod image_loader;
pub mod mini_player;
pub mod player_bar;
pub mod shortcuts_dialog;
pub mod sidebar;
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
        provider.load_from_string(theme::CSS_ANTHROPIC);
        assert!(errors.borrow().is_empty(), "{:#?}", errors.borrow());
    }
}
