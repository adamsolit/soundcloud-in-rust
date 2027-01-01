use gtk4 as gtk;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

use crate::ui::cover_viewer::CoverViewer;
use crate::ui::icons::{self, Icon};
use crate::ui::player_bar::PlayerBar;
use crate::ui::sidebar::{NavTarget, Sidebar};
use crate::ui::views::{
    ArtistProfileView, LibraryView, MessagesView, NotificationsView, SearchView, SettingsView,
    StreamView, TrackDetailView, UploadView,
};

pub struct MainWindow {
    window: adw::ApplicationWindow,
    toast_overlay: adw::ToastOverlay,
    cover_viewer: CoverViewer,
    /// The open cover belongs to the player, not to a page.
    cover_follows_player: std::cell::Cell<bool>,
    sidebar: Rc<Sidebar>,
    view_stack: gtk::Stack,
    player_bar: Rc<PlayerBar>,
    pub mini_player: Rc<crate::ui::mini_player::MiniPlayerWindow>,
    pub header: adw::HeaderBar,
    btn_back: gtk::Button,
    pub body_box: gtk::Box,
    pub is_mini_player: Rc<std::cell::Cell<bool>>,
    pub normal_size: Rc<std::cell::Cell<(i32, i32)>>,
    pub profile_avatar: adw::Avatar,
    pub btn_profile: gtk::Button,
    pub stream_view: Rc<StreamView>,
    pub search_view: Rc<SearchView>,
    pub library_view: Rc<LibraryView>,
    pub artist_profile_view: Rc<ArtistProfileView>,
    pub notifications_view: Rc<NotificationsView>,
    pub messages_view: Rc<MessagesView>,
    pub upload_view: Rc<UploadView>,
    pub track_detail_view: Rc<TrackDetailView>,
    pub settings_view: Rc<SettingsView>,
    on_view_changed: crate::ui::Callback<dyn Fn(&str)>,
}

impl MainWindow {
    pub fn new(app: &adw::Application) -> Self {
        gtk::Window::set_default_icon_name("soundcloud");

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("SoundCloud")
            .icon_name("soundcloud")
            .default_width(1120)
            .default_height(760)
            .width_request(660)
            .height_request(420)
            .css_classes(["cloudpulse-main-window"])
            .build();

        icons::follow_scale(&window);

        // Enforce dark mode scheme
        let style_manager = adw::StyleManager::default();
        style_manager.set_color_scheme(adw::ColorScheme::ForceDark);

        let root_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .build();

        // The header sits inside the content area and carries the page title, so the window
        // needs no separate title strip
        let page_title = gtk::Label::builder()
            .label("Discover")
            .css_classes(["page-title"])
            .build();
        let back_content = gtk::Box::builder().spacing(6).build();
        back_content.append(&icons::image(Icon::Back, 16));
        back_content.append(&gtk::Label::new(Some("Back")));
        let btn_back = gtk::Button::builder()
            .child(&back_content)
            .css_classes(["filter-chip"])
            .valign(gtk::Align::Center)
            .build();
        btn_back.set_visible(false);

        let header = adw::HeaderBar::builder()
            .title_widget(&gtk::Box::builder().build())
            .show_end_title_buttons(true)
            .show_start_title_buttons(true)
            .build();
        header.pack_start(&btn_back);
        header.pack_start(&page_title);

        // Top-right header buttons for Profile, Notifications & Messages
        let profile_avatar = adw::Avatar::builder()
            .size(28)
            .custom_image(&icons::paintable(Icon::Avatar, false))
            .show_initials(false)
            .css_classes(["header-profile-avatar"])
            .build();

        let btn_profile = gtk::Button::builder()
            .child(&profile_avatar)
            .css_classes(["header-profile-btn"])
            .tooltip_text("Account & Settings")
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .build();

        let btn_messages = gtk::Button::builder()
            .css_classes(["btn-transport"])
            .tooltip_text("Messages")
            .valign(gtk::Align::Center)
            .build();

        let btn_notifications = gtk::Button::builder()
            .css_classes(["btn-transport"])
            .tooltip_text("Notifications")
            .valign(gtk::Align::Center)
            .build();

        icons::set_on_button(&btn_messages, Icon::Mail, false);
        icons::set_on_button(&btn_notifications, Icon::Bell, false);

        let notifications_view = Rc::new(NotificationsView::new());
        let messages_view = Rc::new(MessagesView::new());

        // Notifications Popover Overlay
        let notif_popover = gtk::Popover::builder()
            .autohide(true)
            .has_arrow(true)
            .position(gtk::PositionType::Bottom)
            .build();
        crate::ui::play_key::attach(&notif_popover);
        notif_popover.set_parent(&btn_notifications);

        let notif_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .width_request(400)
            .height_request(480)
            .build();
        notif_box.append(notifications_view.widget());
        notif_popover.set_child(Some(&notif_box));

        let notif_pop_clone = notif_popover.clone();
        btn_notifications.connect_clicked(move |_| {
            notif_pop_clone.popup();
        });

        // Messages Popover Overlay
        let msg_popover = gtk::Popover::builder()
            .autohide(true)
            .has_arrow(true)
            .position(gtk::PositionType::Bottom)
            .build();
        crate::ui::play_key::attach(&msg_popover);
        msg_popover.set_parent(&btn_messages);

        let msg_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .width_request(580)
            .height_request(520)
            .build();
        msg_box.append(messages_view.widget());
        msg_popover.set_child(Some(&msg_box));

        let msg_pop_clone = msg_popover.clone();
        btn_messages.connect_clicked(move |_| {
            msg_pop_clone.popup();
        });

        // pack_end places widgets from right to left: Profile (right), Notifications (mid), Messages (left)
        header.pack_end(&btn_profile);
        header.pack_end(&btn_notifications);
        header.pack_end(&btn_messages);

        // Body: Sidebar + Main Content View Stack
        let body_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .hexpand(true)
            .vexpand(true)
            .build();

        let sidebar = Rc::new(Sidebar::new());
        sidebar.widget().set_hexpand(false);
        sidebar.widget().set_hexpand_set(true);
        // The frame moves the window, like a title bar would
        body_box.append(&gtk::WindowHandle::builder().child(sidebar.widget()).build());

        let view_stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .hhomogeneous(false) // One wide page must not widen all the others
            .transition_duration(120)
            .hexpand(true)
            .vexpand(true)
            .build();

        let stream_view = Rc::new(StreamView::new());
        let search_view = Rc::new(SearchView::new());
        let library_view = Rc::new(LibraryView::new());
        let artist_profile_view = Rc::new(ArtistProfileView::new());
        let upload_view = Rc::new(UploadView::new());
        let track_detail_view = Rc::new(TrackDetailView::new());
        let settings_view = Rc::new(SettingsView::new());

        view_stack.add_named(stream_view.widget(), Some("discover"));
        view_stack.add_named(search_view.widget(), Some("search"));
        view_stack.add_named(library_view.widget(), Some("library"));
        view_stack.add_named(artist_profile_view.widget(), Some("artist_profile"));
        view_stack.add_named(upload_view.widget(), Some("upload"));
        view_stack.add_named(track_detail_view.widget(), Some("track_detail"));
        view_stack.add_named(settings_view.widget(), Some("settings"));

        view_stack.set_visible_child_name("discover");

        // Titles and Back follow the visible page, however it was reached
        let (title, back, nav) = (page_title, btn_back.clone(), Rc::clone(&sidebar));
        view_stack.connect_visible_child_name_notify(move |stack| {
            let name = stack.visible_child_name().unwrap_or_default();
            let page = match name.as_str() {
                "discover" => Some(("Discover", NavTarget::Discover)),
                "search" => Some(("Search", NavTarget::Search)),
                "library" => Some(("Library", NavTarget::Library)),
                "upload" => Some(("Upload", NavTarget::Upload)),
                "settings" => Some(("Settings", NavTarget::Settings)),
                _ => None,
            };
            title.set_visible(page.is_some());
            back.set_visible(page.is_none());
            if let Some((text, target)) = page {
                title.set_label(text);
                nav.set_active(target);
            }
        });

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .overflow(gtk::Overflow::Hidden)
            .hexpand(true)
            .build();
        content.append(&header);
        content.append(&view_stack);
        body_box.append(&content);
        // Toasts appear above the player bar instead of covering its controls
        let toast_overlay = adw::ToastOverlay::new();
        // The enlarged cover hides the page but leaves the player usable
        let cover_viewer = CoverViewer::new();
        let page = gtk::Overlay::builder().child(&body_box).build();
        page.add_overlay(cover_viewer.widget());
        toast_overlay.set_child(Some(&page));
        root_box.append(&toast_overlay);

        // Persistent bottom player bar
        let player_bar = Rc::new(PlayerBar::new());
        root_box.append(player_bar.widget());

        window.set_content(Some(&root_box));

        // Side-by-side tiling: the player sheds controls so the timeline always keeps some room
        let secondary = player_bar.secondary_controls();
        let optional = player_bar.optional_controls();
        for (condition, hidden) in [
            ("max-width: 1000px", secondary.to_vec()),
            ("max-width: 780px", [&secondary[..], &optional[..]].concat()),
        ] {
            let Ok(condition) = adw::BreakpointCondition::parse(condition) else {
                continue;
            };
            let breakpoint = adw::Breakpoint::new(condition);
            for widget in &hidden {
                breakpoint.add_setter(widget, "visible", Some(&false.to_value()));
            }
            window.add_breakpoint(breakpoint);
        }

        let on_view_changed: crate::ui::Callback<dyn Fn(&str)> =
            Rc::new(std::cell::RefCell::new(None));

        let is_mini_player = Rc::new(std::cell::Cell::new(false));
        let normal_size = Rc::new(std::cell::Cell::new((1120, 760)));

        let mini_player = Rc::new(crate::ui::mini_player::MiniPlayerWindow::new(app));
        let win_for_close = window.clone();
        let is_mini_close = Rc::clone(&is_mini_player);
        mini_player.window().connect_close_request(move |mini_w| {
            is_mini_close.set(false);
            mini_w.set_visible(false);
            win_for_close.set_visible(true);
            win_for_close.present();
            glib::Propagation::Stop
        });

        Self {
            window,
            toast_overlay,
            cover_viewer,
            cover_follows_player: Default::default(),
            sidebar,
            view_stack,
            player_bar,
            mini_player,
            header,
            btn_back,
            body_box,
            is_mini_player,
            normal_size,
            profile_avatar,
            btn_profile,
            stream_view,
            search_view,
            library_view,
            artist_profile_view,
            notifications_view,
            messages_view,
            upload_view,
            track_detail_view,
            settings_view,
            on_view_changed,
        }
    }

    pub fn mini_player(&self) -> &crate::ui::mini_player::MiniPlayerWindow {
        &self.mini_player
    }

    pub fn toggle_mini_player(&self) {
        let is_mini = self.is_mini_player.get();
        if is_mini {
            self.is_mini_player.set(false);
            self.mini_player.window().set_visible(false);
            self.window.set_visible(true);
            self.window.present();
        } else {
            self.is_mini_player.set(true);
            self.window.set_visible(false);
            self.mini_player.window().set_visible(true);
            self.mini_player.window().present();
        }
    }

    pub fn toggle_sidebar(&self) {
        let cur = self.sidebar.widget().is_visible();
        self.sidebar.widget().set_visible(!cur);
    }

    pub fn update_user_profile(&self, user: Option<&crate::models::user::UserProfile>) {
        if let Some(u) = user {
            self.btn_profile
                .set_tooltip_text(Some(&format!("@{} (Account & Settings)", u.username)));
            crate::ui::image_loader::load_into_avatar(
                &self.profile_avatar,
                u.avatar_url.as_deref(),
            );
        } else {
            self.btn_profile
                .set_tooltip_text(Some("Account & Settings"));
            self.profile_avatar.set_custom_image(None::<&gdk4::Texture>);
        }
    }

    /// Brings the app to the front, whether it is hidden, minimized or a mini player.
    pub fn reveal(&self) {
        if self.is_mini_player.get() {
            self.mini_player.window().present();
        } else {
            self.window.present();
        }
    }

    pub fn present(&self) {
        self.window.present();
    }

    pub fn window(&self) -> &adw::ApplicationWindow {
        &self.window
    }

    pub fn player_bar(&self) -> Rc<PlayerBar> {
        Rc::clone(&self.player_bar)
    }

    pub fn sidebar(&self) -> Rc<Sidebar> {
        Rc::clone(&self.sidebar)
    }

    /// Opens the playing track's cover, or closes it again.
    pub fn toggle_cover(&self) {
        if self.cover_viewer.is_open() {
            self.cover_viewer.close();
        } else if let Some(url) = self.player_bar.cover_url() {
            self.cover_follows_player.set(true);
            self.cover_viewer.open(&url);
        }
    }

    /// Opens another cover, e.g. a playlist's.
    pub fn open_cover(&self, url: &str) {
        self.cover_follows_player.set(false);
        self.cover_viewer.open(url);
    }

    /// Returns whether there was an open cover to close.
    pub fn close_cover(&self) -> bool {
        let was_open = self.cover_viewer.is_open();
        self.cover_viewer.close();
        was_open
    }

    /// Call after the player switched tracks.
    pub fn refresh_cover(&self) {
        if !self.cover_follows_player.get() {
            return;
        }
        self.cover_viewer
            .update(self.player_bar.cover_url().as_deref());
    }

    /// A message with a button.
    pub fn show_action_toast(&self, message: &str, button: &str, action: impl Fn() + 'static) {
        let toast = adw::Toast::builder()
            .title(message)
            .button_label(button)
            .timeout(0)
            .build();
        toast.connect_button_clicked(move |_| action());
        self.toast_overlay.add_toast(toast);
    }

    /// Like `show_action_toast`, but goes away by itself.
    pub fn show_brief_action_toast(
        &self,
        message: &str,
        button: &str,
        action: impl Fn() + 'static,
    ) {
        let toast = adw::Toast::builder()
            .title(message)
            .button_label(button)
            .timeout(6)
            .build();
        toast.connect_button_clicked(move |_| action());
        self.toast_overlay.add_toast(toast);
    }

    pub fn show_view(&self, name: &str) {
        self.close_cover();
        self.view_stack.set_visible_child_name(name);
        if let Some(ref cb) = *self.on_view_changed.borrow() {
            cb(name);
        }
    }

    pub fn is_view_shown(&self, name: &str) -> bool {
        self.view_stack.visible_child_name().as_deref() == Some(name)
    }

    /// Moves every list on the visible page back to its start.
    pub fn scroll_to_top(&self) {
        fn rewind(widget: &gtk::Widget) {
            if let Some(scroller) = widget.downcast_ref::<gtk::ScrolledWindow>() {
                scroller.vadjustment().set_value(0.0);
            }
            let mut child = widget.first_child();
            while let Some(widget) = child {
                if widget.is_child_visible() {
                    rewind(&widget);
                }
                child = widget.next_sibling();
            }
        }
        if let Some(page) = self.view_stack.visible_child() {
            rewind(&page);
        }
    }

    /// Called for the sidebar and the account button, also when their page is already open.
    pub fn connect_navigate(&self, f: impl Fn(NavTarget) + 'static) {
        let f = Rc::new(f);
        let open = Rc::clone(&f);
        self.sidebar.connect_navigate(move |target| open(target));
        self.btn_profile
            .connect_clicked(move |_| f(NavTarget::Settings));
    }

    /// Called with `false` for back and `true` for forward when a side button of the mouse is used.
    pub fn connect_side_buttons(&self, f: impl Fn(bool) + 'static) {
        let click = gtk::GestureClick::new();
        click.set_button(0);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed(move |click, _, _, _| {
            if let Some(forward) = side_button(click.current_button()) {
                f(forward);
            }
        });
        self.window.add_controller(click);
    }

    pub fn connect_view_changed<F: Fn(&str) + 'static>(&self, f: F) {
        *self.on_view_changed.borrow_mut() = Some(Box::new(f));
    }

    /// Highlights the playing track in every list.
    pub fn set_now_playing(&self, track_id: Option<u64>) {
        crate::ui::track_row::set_now_playing(track_id);
    }

    pub fn show_toast(&self, message: &str) {
        let toast = adw::Toast::builder().title(message).timeout(3).build();
        self.toast_overlay.add_toast(toast);
    }

    pub fn connect_back<F: Fn() + 'static>(&self, f: F) {
        self.btn_back.connect_clicked(move |_| f());
    }

    pub fn queue_redraw_waveforms(&self) {
        self.player_bar.waveform().widget().queue_draw();
        self.track_detail_view.waveform().widget().queue_draw();
        self.window.queue_draw();
    }
}

/// Whether a mouse button means back (`false`) or forward (`true`). GTK numbers the side buttons
/// 8 and 9, after the scroll directions, but 4 and 5 on Windows.
fn side_button(button: u32) -> Option<bool> {
    const BACK: u32 = if cfg!(target_os = "windows") { 4 } else { 8 };
    const FORWARD: u32 = BACK + 1;
    match button {
        BACK => Some(false),
        FORWARD => Some(true),
        _ => None,
    }
}
