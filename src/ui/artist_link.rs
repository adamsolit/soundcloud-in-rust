//! Turns a label showing someone's name into a link to their page.

use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

type Opener = Rc<dyn Fn(u64)>;

thread_local! {
    static OPENER: RefCell<Option<Opener>> = const { RefCell::new(None) };
}

/// Sets what every artist link does. Called once by the application.
pub fn set_opener(open: impl Fn(u64) + 'static) {
    OPENER.set(Some(Rc::new(open)));
}

/// Shows whether `label` leads anywhere right now.
pub fn set_active(label: &gtk::Label, active: bool) {
    if active {
        label.add_css_class("text-link");
    } else {
        label.remove_css_class("text-link");
    }
    label.set_cursor_from_name(active.then_some("pointer"));
}

/// Makes `label` open the page of the user returned by `user_id` at the time of the click.
pub fn attach_dynamic(label: &gtk::Label, user_id: impl Fn() -> Option<u64> + 'static) {
    let click = gtk::GestureClick::new();
    // Claiming the press keeps the row around the label from also reacting, e.g. by playing
    click.connect_pressed({
        let label = label.downgrade();
        move |gesture, _, _, _| {
            if label
                .upgrade()
                .is_some_and(|l| l.has_css_class("text-link"))
            {
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        }
    });
    let weak = label.downgrade();
    click.connect_released(move |_, _, _, _| {
        let Some(id) = user_id() else { return };
        // The page would open behind the queue
        if let Some(popover) = weak
            .upgrade()
            .and_then(|l| l.ancestor(gtk::Popover::static_type()))
            .and_downcast::<gtk::Popover>()
        {
            popover.popdown();
        }
        let open = OPENER.with_borrow(|opener| opener.clone());
        if let Some(open) = open {
            open(id);
        }
    });
    label.add_controller(click);
}

/// Makes `label` a link to a fixed user. Without an id it stays plain text.
pub fn attach(label: &gtk::Label, user_id: Option<u64>) {
    if user_id.is_some() {
        set_active(label, true);
        attach_dynamic(label, move || user_id);
    }
}
