pub mod context_menu;
pub mod image_loader;
pub mod mini_player;
pub mod player_bar;
pub mod shortcuts_dialog;
pub mod sidebar;
pub mod theme;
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
    fn test_css_loads_validly() {
        let _ = gtk::init();
        let provider = gtk::CssProvider::new();
        provider.load_from_string(theme::CSS_ANTHROPIC);
    }
}
