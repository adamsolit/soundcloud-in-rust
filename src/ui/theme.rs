use gtk4 as gtk;
use std::cell::RefCell;

pub const CSS: &str = include_str!("theme.css");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTheme {
    CarbonMonochrome,
}

impl AppTheme {
    pub fn as_str(&self) -> &'static str {
        match self {
            AppTheme::CarbonMonochrome => "carbon",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            AppTheme::CarbonMonochrome => "Carbon Monochrome",
        }
    }

    pub fn from_name(_s: &str) -> Self {
        AppTheme::CarbonMonochrome
    }
}

thread_local! {
    static THEME_PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

pub fn current_theme() -> AppTheme {
    AppTheme::CarbonMonochrome
}

pub fn apply_theme(_theme: AppTheme) {
    THEME_PROVIDER.with(|provider_cell| {
        let mut opt = provider_cell.borrow_mut();
        if opt.is_none() {
            let p = gtk::CssProvider::new();
            if let Some(display) = gdk4::Display::default() {
                gtk::style_context_add_provider_for_display(
                    &display,
                    &p,
                    gtk::STYLE_PROVIDER_PRIORITY_USER + 20,
                );
            }
            p.load_from_string(CSS);
            *opt = Some(p);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_theme_defaults() {
        assert_eq!(AppTheme::from_name("carbon"), AppTheme::CarbonMonochrome);
        assert_eq!(AppTheme::from_name("obsidian"), AppTheme::CarbonMonochrome);
        assert_eq!(AppTheme::from_name("unknown"), AppTheme::CarbonMonochrome);
        assert_eq!(AppTheme::CarbonMonochrome.as_str(), "carbon");
        assert_eq!(
            AppTheme::CarbonMonochrome.display_name(),
            "Carbon Monochrome"
        );
    }
}
