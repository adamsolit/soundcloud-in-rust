use gtk4 as gtk;
use std::cell::RefCell;

pub const CSS_ANTHROPIC: &str = include_str!("theme_anthropic.css");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTheme {
    AnthropicClassical,
}

impl AppTheme {
    pub fn as_str(&self) -> &'static str {
        match self {
            AppTheme::AnthropicClassical => "anthropic",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            AppTheme::AnthropicClassical => "Carbon Monochrome",
        }
    }

    pub fn from_name(_s: &str) -> Self {
        AppTheme::AnthropicClassical
    }
}

thread_local! {
    static THEME_PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

pub fn current_theme() -> AppTheme {
    AppTheme::AnthropicClassical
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
            p.load_from_string(CSS_ANTHROPIC);
            *opt = Some(p);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_theme_defaults() {
        assert_eq!(
            AppTheme::from_name("anthropic"),
            AppTheme::AnthropicClassical
        );
        assert_eq!(
            AppTheme::from_name("obsidian"),
            AppTheme::AnthropicClassical
        );
        assert_eq!(AppTheme::from_name("unknown"), AppTheme::AnthropicClassical);
        assert_eq!(AppTheme::AnthropicClassical.as_str(), "anthropic");
        assert_eq!(
            AppTheme::AnthropicClassical.display_name(),
            "Carbon Monochrome"
        );
    }
}
