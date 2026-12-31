//! Centered placeholders for lists that are empty or failed to load.

use crate::ui::icons::{self, Icon};
use gtk::prelude::*;
use gtk4 as gtk;

/// Removes every child of a list container.
pub fn clear(list: &gtk::Box) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

pub fn message(icon: Icon, title: &str, body: &str) -> gtk::Box {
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
            .paintable(&icons::paintable(icon, false))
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
    let page = message(Icon::Warning, title, body);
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

/// Pulsing placeholder rows shown while a list loads for the first time.
pub fn skeleton_rows(count: usize) -> gtk::Box {
    let block = |width: i32, height: i32| {
        gtk::Box::builder()
            .width_request(width)
            .height_request(height)
            .halign(gtk::Align::Start)
            .css_classes(["skeleton-block"])
            .build()
    };
    let list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .build();
    for i in 0..count {
        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["skeleton-row"])
            .build();
        row.append(&block(40, 40));
        let lines = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(7)
            .valign(gtk::Align::Center)
            .build();
        lines.append(&block(180 + (i as i32 * 67) % 160, 12));
        lines.append(&block(90 + (i as i32 * 41) % 70, 10));
        row.append(&lines);
        list.append(&row);
    }
    list
}
