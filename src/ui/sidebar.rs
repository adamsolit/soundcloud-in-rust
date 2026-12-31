use crate::ui::Callback;
use crate::ui::icons::{self, Icon};
use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::models::user::UserProfile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTarget {
    Discover,
    Search,
    Library,
    Notifications,
    Messages,
    Upload,
    Settings,
}

pub struct Sidebar {
    container: gtk::Box,
    buttons: Vec<(NavTarget, gtk::Button)>,
    icons: Vec<(Icon, gtk::Image)>,
    labels: Vec<gtk::Label>,
    btn_boxes: Vec<gtk::Box>,
    brand_box: gtk::Box,
    brand_icon: gtk::Image,
    brand_label: gtk::Label,
    btn_toggle: gtk::Button,
    is_collapsed: Rc<Cell<bool>>,
    on_navigate: Callback<dyn Fn(NavTarget)>,
    on_collapse_changed: Callback<dyn Fn(bool)>,
    apply_collapse: Rc<dyn Fn(bool)>,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self::new()
    }
}

impl Sidebar {
    pub fn new() -> Self {
        let is_collapsed = Rc::new(Cell::new(false));

        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .css_classes(["sidebar-panel"])
            .width_request(158)
            .hexpand(false)
            .build();
        container.set_hexpand_set(true);

        // Brand logo header with official SoundCloud vector icon & collapse button
        let brand_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .margin_top(4)
            .margin_bottom(14)
            .margin_start(2)
            .margin_end(5)
            .hexpand(false)
            .build();
        brand_box.set_hexpand_set(true);

        let svg_bytes = glib::Bytes::from_static(include_bytes!("../../assets/soundcloud.svg"));
        let png_bytes =
            glib::Bytes::from_static(include_bytes!("../../assets/soundcloud_logo.png"));
        let texture = gdk::Texture::from_bytes(&svg_bytes)
            .or_else(|_| gdk::Texture::from_bytes(&png_bytes))
            .ok();
        let brand_icon = gtk::Image::builder()
            .pixel_size(24)
            .valign(gtk::Align::Center)
            .build();
        if let Some(ref t) = texture {
            brand_icon.set_paintable(Some(t));
        } else {
            icons::set_on_image(&brand_icon, Icon::Note, false);
        }

        let brand_label = gtk::Label::builder()
            .label("SoundCloud")
            .css_classes(["brand-label"])
            .xalign(0.0)
            .valign(gtk::Align::Center)
            .hexpand(true) // Keeps the button at the edge, however wide the text turns out
            .build();

        let toggle_icon = icons::image(Icon::Collapse, 18);
        let btn_toggle = gtk::Button::builder()
            .child(&toggle_icon)
            .css_classes(["btn-sidebar-toggle"])
            .tooltip_text("Collapse Sidebar (Ctrl+B)")
            .valign(gtk::Align::Center)
            .halign(gtk::Align::End)
            .hexpand(false)
            .build();
        btn_toggle.set_hexpand_set(true);

        brand_box.append(&brand_icon);
        brand_box.append(&brand_label);
        brand_box.append(&btn_toggle);
        container.append(&brand_box);

        let nav_items = [
            (NavTarget::Discover, Icon::Discover, "Discover"),
            (NavTarget::Search, Icon::Search, "Search"),
            (NavTarget::Library, Icon::Library, "Library"),
            (NavTarget::Upload, Icon::Upload, "Upload"),
            (NavTarget::Settings, Icon::Settings, "Settings"),
        ];

        let mut buttons = Vec::new();
        let mut nav_icons = Vec::new();
        let mut labels = Vec::new();
        let mut btn_boxes = Vec::new();
        let on_navigate: Callback<dyn Fn(NavTarget)> = Rc::new(RefCell::new(None));
        let on_collapse_changed: Callback<dyn Fn(bool)> = Rc::new(RefCell::new(None));

        for (target, icon, label_text) in nav_items {
            let btn_box = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(10)
                .halign(gtk::Align::Start)
                .hexpand(false)
                .build();
            btn_box.set_hexpand_set(true);

            let btn_icon = icons::image(icon, 20);

            let label = gtk::Label::builder()
                .label(label_text)
                .halign(gtk::Align::Start)
                .valign(gtk::Align::Center)
                .hexpand(false)
                .build();
            label.set_hexpand_set(true);

            btn_box.append(&btn_icon);
            btn_box.append(&label);

            let btn = gtk::Button::builder()
                .child(&btn_box)
                .css_classes(["nav-button"])
                .halign(gtk::Align::Fill)
                .hexpand(false)
                .build();
            btn.set_hexpand_set(true);

            // Icons need names only once the labels are hidden
            btn.set_tooltip_text(Some(label_text));
            btn.set_has_tooltip(false);

            if target == NavTarget::Discover {
                btn.add_css_class("active");
                icons::set_on_image(&btn_icon, icon, true);
            }

            container.append(&btn);
            buttons.push((target, btn));
            nav_icons.push((icon, btn_icon));
            labels.push(label);
            btn_boxes.push(btn_box);
        }

        // Connect button activations
        for (target, btn) in &buttons {
            let t = *target;
            let nav_cb = Rc::clone(&on_navigate);
            btn.connect_clicked(move |_| {
                if let Some(ref cb) = *nav_cb.borrow() {
                    cb(t);
                }
            });
        }

        // Bottom spacer to push content up cleanly
        let spacer = gtk::Box::builder().vexpand(true).hexpand(false).build();
        spacer.set_hexpand_set(true);
        container.append(&spacer);

        // Define unified collapse state applier
        let is_col_apply = Rc::clone(&is_collapsed);
        let container_apply = container.clone();
        let brand_icon_apply = brand_icon.clone();
        let brand_label_apply = brand_label.clone();
        let brand_box_apply = brand_box.clone();
        let btn_toggle_apply = btn_toggle.clone();
        let labels_apply = labels.clone();
        let btn_boxes_apply = btn_boxes.clone();
        let buttons_apply: Vec<gtk::Button> = buttons.iter().map(|(_, b)| b.clone()).collect();
        let on_col_cb = Rc::clone(&on_collapse_changed);

        let apply_collapse: Rc<dyn Fn(bool)> = Rc::new(move |collapsed: bool| {
            is_col_apply.set(collapsed);
            if collapsed {
                container_apply.set_width_request(54);
                container_apply.add_css_class("collapsed");
                brand_icon_apply.set_visible(false);
                brand_label_apply.set_visible(false);
                brand_box_apply.set_halign(gtk::Align::Center);
                brand_box_apply.set_margin_end(2);
                icons::set_on_image(&toggle_icon, Icon::Expand, false);
                btn_toggle_apply.set_tooltip_text(Some("Expand Sidebar (Ctrl+B)"));
                for l in &labels_apply {
                    l.set_visible(false);
                }
                for b in &buttons_apply {
                    b.set_has_tooltip(true);
                }
                for b in &btn_boxes_apply {
                    b.set_halign(gtk::Align::Center);
                }
            } else {
                container_apply.set_width_request(158);
                container_apply.remove_css_class("collapsed");
                brand_icon_apply.set_visible(true);
                brand_label_apply.set_visible(true);
                brand_box_apply.set_halign(gtk::Align::Fill);
                brand_box_apply.set_margin_end(5);
                icons::set_on_image(&toggle_icon, Icon::Collapse, false);
                btn_toggle_apply.set_tooltip_text(Some("Collapse Sidebar (Ctrl+B)"));
                for l in &labels_apply {
                    l.set_visible(true);
                }
                for b in &buttons_apply {
                    b.set_has_tooltip(false);
                }
                for b in &btn_boxes_apply {
                    b.set_halign(gtk::Align::Start);
                }
            }
            container_apply.queue_resize();
            if let Some(parent) = container_apply.parent() {
                parent.queue_resize();
            }
            if let Some(ref cb) = *on_col_cb.borrow() {
                cb(collapsed);
            }
        });

        // Connect toggle button
        let apply_toggle = Rc::clone(&apply_collapse);
        let is_col_toggle = Rc::clone(&is_collapsed);
        btn_toggle.connect_clicked(move |_| {
            let next = !is_col_toggle.get();
            apply_toggle(next);
        });

        Self {
            container,
            buttons,
            icons: nav_icons,
            labels,
            btn_boxes,
            brand_box,
            brand_icon,
            brand_label,
            btn_toggle,
            is_collapsed,
            on_navigate,
            on_collapse_changed,
            apply_collapse,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.container
    }

    pub fn set_active(&self, target: NavTarget) {
        for ((t, btn), (icon, image)) in self.buttons.iter().zip(&self.icons) {
            icons::set_on_image(image, *icon, *t == target);
            if *t == target {
                btn.add_css_class("active");
            } else {
                btn.remove_css_class("active");
            }
        }
    }

    pub fn toggle(&self) {
        let next = !self.is_collapsed.get();
        self.set_collapsed(next);
    }

    pub fn set_collapsed(&self, collapsed: bool) {
        (self.apply_collapse)(collapsed);
    }

    pub fn is_collapsed(&self) -> bool {
        self.is_collapsed.get()
    }

    pub fn connect_collapse_changed<F: Fn(bool) + 'static>(&self, f: F) {
        *self.on_collapse_changed.borrow_mut() = Some(Box::new(f));
    }

    pub fn update_user_profile(&self, _user: Option<&UserProfile>) {
        // User profile is now rendered in top-right headerbar
    }

    pub fn connect_navigate<F: Fn(NavTarget) + 'static>(&self, f: F) {
        *self.on_navigate.borrow_mut() = Some(Box::new(f));
    }
}
