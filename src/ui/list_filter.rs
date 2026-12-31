//! The filter box and sort menu above a track list.

use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::models::track::Track;
use crate::ui::Callback;
use crate::ui::icons::{self, Icon};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    /// The list's own order.
    #[default]
    Listed,
    Reversed,
    Title,
    Artist,
    Shortest,
    Longest,
}

/// Text as it is compared: lower case, and without the Arabic marks and letter variants that people
/// leave out when typing.
fn simplify(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{064B}'..='\u{0652}' | '\u{0670}' | '\u{0640}'))
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
            'ى' => 'ي',
            'ة' => 'ه',
            other => other,
        })
        .collect()
}

/// Indexes of the tracks to show, in order. Every word of `query` has to be in the title or artist.
pub fn arrange(tracks: &[Track], query: &str, sort: Sort) -> Vec<usize> {
    let query = simplify(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut shown: Vec<usize> = (0..tracks.len())
        .filter(|&i| {
            if words.is_empty() {
                return true;
            }
            let text = simplify(&format!("{} {}", tracks[i].title, tracks[i].artist_name()));
            words.iter().all(|word| text.contains(word))
        })
        .collect();
    match sort {
        Sort::Listed => {}
        Sort::Reversed => shown.reverse(),
        Sort::Title => shown.sort_by_cached_key(|&i| simplify(&tracks[i].title)),
        Sort::Artist => shown.sort_by_cached_key(|&i| simplify(tracks[i].artist_name())),
        Sort::Shortest => shown.sort_by_key(|&i| tracks[i].duration),
        Sort::Longest => shown.sort_by_key(|&i| std::cmp::Reverse(tracks[i].duration)),
    }
    shown
}

pub struct ListFilter {
    row: gtk::Box,
    entry: gtk::SearchEntry,
    sort_button: gtk::Button,
    sort: Rc<Cell<Sort>>,
    names: [&'static str; 2],
    on_change: Callback<dyn Fn()>,
}

impl ListFilter {
    /// `listed` and `reversed` name the list's own order and its opposite.
    pub fn new(listed: &'static str, reversed: &'static str) -> Self {
        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .margin_bottom(8)
            .visible(false)
            .build();
        let entry = gtk::SearchEntry::builder()
            .placeholder_text("Filter by title or artist")
            .css_classes(["sc-search-entry", "list-filter"])
            .hexpand(true)
            .build();
        icons::replace_search_icons(&entry);
        let sort_button = gtk::Button::builder()
            .css_classes(["filter-chip"])
            .valign(gtk::Align::Center)
            .tooltip_text("Change the order")
            .build();
        crate::ui::set_icon_label(&sort_button, Icon::Sort, false, listed);
        row.append(&entry);
        row.append(&sort_button);

        let filter = Self {
            row,
            entry,
            sort_button,
            sort: Rc::default(),
            names: [listed, reversed],
            on_change: Rc::new(RefCell::new(None)),
        };
        let changed = Rc::clone(&filter.on_change);
        filter.entry.connect_search_changed(move |_| {
            if let Some(ref cb) = *changed.borrow() {
                cb();
            }
        });
        filter.entry.connect_stop_search(|entry| entry.set_text(""));
        filter.build_menu();
        filter
    }

    fn build_menu(&self) {
        let popover = gtk::Popover::builder()
            .autohide(true)
            .has_arrow(false)
            .position(gtk::PositionType::Bottom)
            .css_classes(["track-context-popover"])
            .build();
        crate::ui::play_key::attach(&popover);
        popover.set_parent(&self.sort_button);
        let parent = popover.clone();
        self.sort_button.connect_destroy(move |_| parent.unparent());
        let menu = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .width_request(170)
            .css_classes(["context-menu-box"])
            .build();
        for (sort, label) in [
            (Sort::Listed, self.names[0]),
            (Sort::Reversed, self.names[1]),
            (Sort::Title, "Title"),
            (Sort::Artist, "Artist"),
            (Sort::Shortest, "Shortest first"),
            (Sort::Longest, "Longest first"),
        ] {
            let item = gtk::Button::builder()
                .label(label)
                .css_classes(["flat", "context-menu-item"])
                .build();
            if let Some(text) = item.child() {
                text.set_halign(gtk::Align::Start);
            }
            let (current, changed) = (Rc::clone(&self.sort), Rc::clone(&self.on_change));
            let (button, popover) = (self.sort_button.downgrade(), popover.downgrade());
            item.connect_clicked(move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
                if current.replace(sort) == sort {
                    return;
                }
                if let Some(button) = button.upgrade() {
                    crate::ui::set_icon_label(&button, Icon::Sort, false, label);
                }
                if let Some(ref cb) = *changed.borrow() {
                    cb();
                }
            });
            menu.append(&item);
        }
        popover.set_child(Some(&menu));
        let popover = popover.downgrade();
        self.sort_button.connect_clicked(move |_| {
            if let Some(popover) = popover.upgrade() {
                popover.popup();
            }
        });
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.row
    }

    pub fn set_visible(&self, visible: bool) {
        self.row.set_visible(visible);
    }

    pub fn arrange(&self, tracks: &[Track]) -> Vec<usize> {
        arrange(tracks, &self.entry.text(), self.sort.get())
    }

    /// Whether the list is complete and in its own order.
    pub fn is_neutral(&self) -> bool {
        self.sort.get() == Sort::Listed && self.entry.text().trim().is_empty()
    }

    /// Back to the full list, without reporting a change.
    pub fn reset(&self) {
        let callback = self.on_change.borrow_mut().take();
        self.entry.set_text("");
        self.sort.set(Sort::Listed);
        crate::ui::set_icon_label(&self.sort_button, Icon::Sort, false, self.names[0]);
        *self.on_change.borrow_mut() = callback;
    }

    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(f));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u64, title: &str, artist: &str, seconds: u64) -> Track {
        serde_json::from_value(serde_json::json!({
            "id": id, "title": title, "duration": seconds * 1000,
            "user": { "id": 1, "username": artist },
        }))
        .unwrap()
    }

    fn list() -> Vec<Track> {
        vec![
            track(0, "Banana", "Zoe", 30),
            track(1, "apple pie", "Adam", 10),
            track(2, "سُورَةُ الإخلاص", "القارئ", 20),
        ]
    }

    #[test]
    fn filters_by_every_word_in_title_or_artist() {
        let list = list();
        assert_eq!(arrange(&list, "", Sort::Listed), [0, 1, 2]);
        assert_eq!(arrange(&list, "PIE adam", Sort::Listed), [1]);
        assert!(arrange(&list, "pie zoe", Sort::Listed).is_empty());
        // Typed without vowel marks or hamza
        assert_eq!(arrange(&list, "سوره الاخلاص", Sort::Listed), [2]);
    }

    #[test]
    fn sorts_without_regard_to_case() {
        let list = list();
        assert_eq!(arrange(&list, "", Sort::Title), [1, 0, 2]);
        assert_eq!(arrange(&list, "", Sort::Artist), [1, 0, 2]);
        assert_eq!(arrange(&list, "", Sort::Shortest), [1, 2, 0]);
        assert_eq!(arrange(&list, "", Sort::Longest), [0, 2, 1]);
        assert_eq!(arrange(&list, "", Sort::Reversed), [2, 1, 0]);
    }
}
