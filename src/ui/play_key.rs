//! Makes the space bar play and pause everywhere, not only while the main window has the keys.
//!
//! An open popover receives every key itself, and a dialog is a window of its own, so the main
//! window's shortcuts don't reach either of them.

use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

/// CSS class of widgets that belong to a text field: clicking them doesn't leave it.
pub const KEEPS_TYPING: &str = "keeps-typing";

type Handler = Rc<dyn Fn()>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

/// Sets what the space bar does in popovers and dialogs. Called once by the application.
pub fn set_handler(toggle: impl Fn() + 'static) {
    HANDLER.set(Some(Rc::new(toggle)));
}

/// Lets the space bar play and pause while `surface`, a popover or a dialog, is open.
pub fn attach(surface: &impl IsA<gtk::Widget>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(|keys, key, _, _| {
        let typing = keys
            .widget()
            .and_then(|widget| focus_of(&widget))
            .is_some_and(|focus| is_text_input(&focus));
        if key != gdk::Key::space || typing {
            return glib::Propagation::Proceed;
        }
        if let Some(toggle) = HANDLER.with_borrow(Clone::clone) {
            toggle();
        }
        glib::Propagation::Stop
    });
    surface.add_controller(keys);
    release_text_on_click(surface);
}

/// Clicking away from a text field leaves it. GTK keeps the cursor there when the click lands on
/// something that takes no focus, such as a track, and the field would go on receiving the
/// playback keys.
pub fn release_text_on_click(surface: &impl IsA<gtk::Widget>) {
    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    click.connect_pressed(|click, _, x, y| {
        let Some(surface) = click.widget() else {
            return;
        };
        let Some(focus) = focus_of(&surface).filter(is_text_input) else {
            return;
        };
        // The coordinates mean nothing for a field in a popover above this surface
        let same_surface = focus.native() == surface.native();
        let on_text = surface
            .pick(x, y, gtk::PickFlags::DEFAULT)
            .is_some_and(|widget| is_text_input(&widget) || keeps_typing(&widget));
        if same_surface
            && !on_text
            && let Some(window) = surface.root().and_downcast::<gtk::Window>()
        {
            gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
        }
    });
    surface.add_controller(click);
}

fn keeps_typing(widget: &gtk::Widget) -> bool {
    std::iter::successors(Some(widget.clone()), |w| w.parent())
        .any(|w| w.has_css_class(KEEPS_TYPING))
}

/// Whether `window` is currently receiving typed text.
pub fn is_typing(window: &gtk::Window) -> bool {
    gtk::prelude::GtkWindowExt::focus(window).is_some_and(|focus| is_text_input(&focus))
}

fn focus_of(widget: &gtk::Widget) -> Option<gtk::Widget> {
    let window = widget.root().and_downcast::<gtk::Window>()?;
    gtk::prelude::GtkWindowExt::focus(&window)
}

fn is_text_input(widget: &gtk::Widget) -> bool {
    widget.is::<gtk::Editable>()
        || widget.is::<gtk::TextView>()
        || widget.ancestor(gtk::Editable::static_type()).is_some()
        || widget.ancestor(gtk::TextView::static_type()).is_some()
}
