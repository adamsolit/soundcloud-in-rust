//! Recent searches in a list below the search field. It opens when the field is clicked, narrows
//! down while typing, and leaves the text cursor in the field the whole time.

use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::ui::icons::{self, Icon};

pub struct RecentList {
    entry: gtk::SearchEntry,
    rows: gtk::Box,
    recent: Rc<RefCell<Vec<String>>>,
    /// The searches on screen, and which of them the arrow keys reached.
    shown: RefCell<Vec<String>>,
    selected: Cell<Option<usize>>,
    /// What the list was narrowed down to.
    typed: RefCell<String>,
    on_pick: Box<dyn Fn(&str)>,
    on_changed: Box<dyn Fn()>,
}

impl RecentList {
    /// `on_pick` gets the chosen search, and `on_changed` is called after `recent` lost some.
    pub fn attach(
        entry: &gtk::SearchEntry,
        recent: Rc<RefCell<Vec<String>>>,
        on_pick: impl Fn(&str) + 'static,
        on_changed: impl Fn() + 'static,
    ) -> Rc<Self> {
        let rows = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Start)
            .visible(false)
            .css_classes(["recent-list", crate::ui::play_key::KEEPS_TYPING])
            .build();
        let list = Rc::new(Self {
            entry: entry.clone(),
            rows,
            recent,
            shown: Default::default(),
            selected: Default::default(),
            typed: Default::default(),
            on_pick: Box::new(on_pick),
            on_changed: Box::new(on_changed),
        });

        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(&list);
        click.connect_pressed(move |_, _, _, _| {
            if let Some(list) = this.upgrade() {
                list.open();
            }
        });
        entry.add_controller(click);

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(&list);
        keys.connect_key_pressed(move |_, key, _, _| {
            this.upgrade().map_or(glib::Propagation::Proceed, |list| {
                if list.press(key) {
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            })
        });
        entry.add_controller(keys);

        let focus = gtk::EventControllerFocus::new();
        let this = Rc::downgrade(&list);
        focus.connect_leave(move |_| {
            if let Some(list) = this.upgrade() {
                list.close();
            }
        });
        entry.add_controller(focus);
        let this = Rc::downgrade(&list);
        entry.connect_unmap(move |_| {
            if let Some(list) = this.upgrade() {
                list.close();
            }
        });
        list
    }

    /// To be laid over the page, below the field. A popover would be a window of its own, which
    /// neither follows the field's width nor shrinks with the list.
    pub fn widget(&self) -> &gtk::Box {
        &self.rows
    }

    /// Shows all recent searches.
    pub fn open(self: &Rc<Self>) {
        self.show(String::new());
    }

    /// Shows those that fit what was typed so far.
    pub fn narrow(self: &Rc<Self>) {
        self.show(self.entry.text().into());
    }

    pub fn close(&self) {
        self.rows.set_visible(false);
    }

    fn show(self: &Rc<Self>, typed: String) {
        let matches = matching(&self.recent.borrow(), &typed);
        if matches.is_empty() {
            self.close();
            return;
        }
        self.selected.set(None);
        // First: GTK keeps the old height of a box that is filled while hidden
        self.rows.set_visible(true);
        while let Some(child) = self.rows.first_child() {
            self.rows.remove(&child);
        }
        self.rows.append(&self.header());
        for search in &matches {
            self.rows.append(&self.row(search));
        }
        self.shown.replace(matches);
        self.typed.replace(typed);
    }

    fn header(self: &Rc<Self>) -> gtk::Box {
        let header = gtk::Box::builder().css_classes(["recent-header"]).build();
        header.append(
            &gtk::Label::builder()
                .label("Recent searches")
                .css_classes(["section-label"])
                .hexpand(true)
                .halign(gtk::Align::Start)
                .build(),
        );
        let clear = gtk::Button::builder()
            .label("Clear all")
            .css_classes(["recent-clear"])
            .can_focus(false)
            .build();
        let this = Rc::downgrade(self);
        clear.connect_clicked(move |_| {
            if let Some(list) = this.upgrade() {
                list.recent.borrow_mut().clear();
                (list.on_changed)();
                list.close();
            }
        });
        header.append(&clear);
        header
    }

    fn row(self: &Rc<Self>, search: &str) -> gtk::Box {
        let content = gtk::Box::builder().spacing(12).build();
        content.append(&icons::image(Icon::History, 16));
        content.append(
            &gtk::Label::builder()
                .label(search)
                .hexpand(true)
                .halign(gtk::Align::Start)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build(),
        );
        // The buttons take no focus, so the cursor stays in the field
        let pick = gtk::Button::builder()
            .child(&content)
            .css_classes(["recent-pick"])
            .hexpand(true)
            .can_focus(false)
            .build();
        let remove = gtk::Button::builder()
            .css_classes(["btn-card-like"])
            .tooltip_text("Remove")
            .valign(gtk::Align::Center)
            .can_focus(false)
            .build();
        icons::set_on_button(&remove, Icon::Close, false);
        icons::resize_on_button(&remove, 14);

        let (this, text) = (Rc::downgrade(self), search.to_string());
        pick.connect_clicked(move |_| {
            if let Some(list) = this.upgrade() {
                list.pick(&text);
            }
        });
        let (this, text) = (Rc::downgrade(self), search.to_string());
        remove.connect_clicked(move |_| {
            if let Some(list) = this.upgrade() {
                list.recent.borrow_mut().retain(|old| *old != text);
                (list.on_changed)();
                // After the click, as this removes the button itself
                glib::idle_add_local_once(move || {
                    let typed = list.typed.borrow().clone();
                    list.show(typed);
                });
            }
        });

        let row = gtk::Box::builder().css_classes(["recent-row"]).build();
        row.append(&pick);
        row.append(&remove);
        row
    }

    fn pick(&self, search: &str) {
        self.close();
        (self.on_pick)(search);
    }

    /// Returns whether the key was for the list.
    fn press(self: &Rc<Self>, key: gdk::Key) -> bool {
        let is_open = self.rows.is_visible();
        match key {
            gdk::Key::Down | gdk::Key::Up if !is_open => self.open(),
            gdk::Key::Down => self.select(true),
            gdk::Key::Up => self.select(false),
            gdk::Key::Escape if is_open => self.close(),
            gdk::Key::Return | gdk::Key::KP_Enter if is_open => {
                let chosen = self
                    .selected
                    .get()
                    .and_then(|i| self.shown.borrow().get(i).cloned());
                let Some(search) = chosen else {
                    return false;
                };
                self.pick(&search);
            }
            _ => return false,
        }
        true
    }

    fn select(&self, down: bool) {
        let next = step(self.selected.get(), self.shown.borrow().len(), down);
        self.selected.set(next);
        // The header comes before the rows
        let mut row = self.rows.first_child().and_then(|h| h.next_sibling());
        let mut index = 0;
        while let Some(widget) = row {
            if Some(index) == next {
                widget.add_css_class("selected");
            } else {
                widget.remove_css_class("selected");
            }
            index += 1;
            row = widget.next_sibling();
        }
    }
}

/// The searches containing `typed`, without one that is typed out already.
fn matching(recent: &[String], typed: &str) -> Vec<String> {
    let typed = typed.trim().to_lowercase();
    recent
        .iter()
        .filter(|search| {
            let search = search.to_lowercase();
            search.contains(&typed) && search != typed
        })
        .cloned()
        .collect()
}

/// The arrow keys go around, passing the field itself, where nothing is selected.
fn step(selected: Option<usize>, count: usize, down: bool) -> Option<usize> {
    match (selected, down) {
        (None, true) => (count > 0).then_some(0),
        (None, false) => count.checked_sub(1),
        (Some(i), true) => (i + 1 < count).then_some(i + 1),
        (Some(i), false) => i.checked_sub(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_narrows_the_list() {
        let recent = ["Daft Punk", "لامية ابن القيم", "punk rock"].map(String::from);
        assert_eq!(matching(&recent, ""), recent);
        assert_eq!(matching(&recent, " PUNK"), ["Daft Punk", "punk rock"]);
        assert_eq!(matching(&recent, "ابن"), ["لامية ابن القيم"]);
        assert!(matching(&recent, "punk rock").is_empty());
    }

    #[test]
    fn arrow_keys_go_around() {
        assert_eq!(step(None, 2, true), Some(0));
        assert_eq!(step(Some(0), 2, true), Some(1));
        assert_eq!(step(Some(1), 2, true), None);
        assert_eq!(step(None, 2, false), Some(1));
        assert_eq!(step(Some(0), 2, false), None);
        assert_eq!(step(None, 0, false), None);
    }
}
