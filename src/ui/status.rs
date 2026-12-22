//! Centered placeholders for lists that are empty or failed to load.

use gtk::prelude::*;
use gtk4 as gtk;

/// Removes every child of a list container.
pub fn clear(list: &gtk::Box) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

pub fn message(icon: &str, title: &str, body: &str) -> gtk::Box {
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .halign(gtk::Align::Center)
        .margin_top(56)
        .margin_bottom(24)
        .css_classes(["status-page"])
        .build();
    page.append(
        &gtk::Image::builder()
            .icon_name(icon)
            .pixel_size(32)
            .margin_bottom(6)
            .css_classes(["status-icon"])
            .build(),
    );
    page.append(
        &gtk::Label::builder()
            .label(title)
            .css_classes(["status-title"])
            .build(),
    );
    if !body.is_empty() {
        page.append(
            &gtk::Label::builder()
                .label(body)
                .css_classes(["status-body"])
                .wrap(true)
                .max_width_chars(52)
                .justify(gtk::Justification::Center)
                .build(),
        );
    }
    page
}

/// Error placeholder with a Retry button.
pub fn error(title: &str, body: &str, on_retry: impl Fn() + 'static) -> gtk::Box {
    let page = message("dialog-warning-symbolic", title, body);
    let retry = gtk::Button::builder()
        .label("Retry")
        .css_classes(["filter-chip"])
        .halign(gtk::Align::Center)
        .margin_top(10)
        .build();
    retry.connect_clicked(move |_| on_retry());
    page.append(&retry);
    page
}
