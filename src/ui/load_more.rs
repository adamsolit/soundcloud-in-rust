//! Loading the next page of a list when the user gets close to its end.

use gtk::prelude::*;
use gtk4 as gtk;

/// How far above the end the next page is requested, so it is usually there in time.
const AHEAD: f64 = 900.0;

/// Calls `load` while the end of the list is near, including when a page is too short to scroll.
/// It is called often: `load` has to ignore calls while a page is on its way.
pub fn attach(scroller: &gtk::ScrolledWindow, load: impl Fn() + Clone + 'static) {
    let position = scroller.vadjustment();
    let check = move |position: &gtk::Adjustment| {
        let shown_to = position.value() + position.page_size();
        if position.page_size() > 0.0 && shown_to + AHEAD >= position.upper() {
            load();
        }
    };
    position.connect_value_changed(check.clone());
    position.connect_changed(check);
}
