use crate::ui::Callback;
use crate::ui::icons::{self, Icon};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

use crate::models::user::UserProfile;
use crate::ui::views::stream::format_count;

/// Values submitted from the "Customize Profile" form.
pub struct ProfileEdit {
    pub username: String,
    pub bio: Option<String>,
    pub city: Option<String>,
    pub country_code: Option<String>,
    pub avatar_path: Option<String>,
}

/// Switches that only store a setting, with their defaults.
pub const PREFERENCES: &[(&str, bool)] = &[
    (crate::app::BACKGROUND_SETTING, false),
    (crate::playback::AUTOPLAY_SETTING, false),
    (crate::updates::SETTING, true),
    #[cfg(target_os = "windows")]
    (crate::crash::GRAPHICS_CARD_SETTING, false),
];

fn switch_row(title: &str, description: &str) -> (gtk::Box, gtk::Switch) {
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .build();
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .build();
    text.append(
        &gtk::Label::builder()
            .label(title)
            .css_classes(["track-card-title"])
            .halign(gtk::Align::Start)
            .build(),
    );
    text.append(
        &gtk::Label::builder()
            .label(description)
            .css_classes(["player-artist"])
            .halign(gtk::Align::Start)
            .xalign(0.0)
            .wrap(true)
            .build(),
    );
    let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
    row.append(&text);
    row.append(&switch);
    (row, switch)
}

pub struct SettingsView {
    container: gtk::Box,
    btn_updates: gtk::Button,
    update_status: gtk::Label,
    // Account section widgets
    account_stack: gtk::Stack,
    guest_box: gtk::Box,
    connected_box: gtk::Box,
    user_avatar: gtk::Image,
    user_name_lbl: gtk::Label,
    user_handle_lbl: gtk::Label,
    user_meta_lbl: gtk::Label,
    oauth_entry: gtk::PasswordEntry,
    btn_open_browser: gtk::Button,
    btn_auto_detect: gtk::Button,
    btn_scan_windows: gtk::Button,
    btn_connect: gtk::Button,
    btn_sync: gtk::Button,
    btn_sign_out: gtk::Button,
    // Profile customization widgets
    avatar_edit_img: gtk::Image,
    btn_choose_avatar: gtk::Button,
    selected_avatar_path: Rc<RefCell<Option<String>>>,
    edit_username_entry: gtk::Entry,
    edit_city_entry: gtk::Entry,
    edit_country_entry: gtk::Entry,
    edit_bio_view: gtk::TextView,
    btn_save_profile: gtk::Button,
    // Client ID section widgets
    client_id_entry: gtk::Entry,
    btn_save_cid: gtk::Button,
    btn_discover_cid: gtk::Button,
    // Cache section
    btn_clear_cache: gtk::Button,
    // Playback & Desktop Preferences
    switch_normalization: gtk::Switch,
    switch_notifications: gtk::Switch,
    switch_discord_rpc: gtk::Switch,
    switch_intercept_links: gtk::Switch,
    preference_switches: Vec<(&'static str, gtk::Switch)>,
    // Status
    status_label: gtk::Label,
    spinner: gtk::Spinner,
    // Callbacks
    updating_switches: Rc<std::cell::Cell<bool>>,
    on_connect_token: Callback<dyn Fn(String)>,
    on_auto_detect_cookie: Callback<dyn Fn()>,
    on_sign_out: Callback<dyn Fn()>,
    on_sync_library: Callback<dyn Fn()>,
    on_save_cid: Callback<dyn Fn(String)>,
    on_discover_cid: Callback<dyn Fn()>,
    on_clear_cache: Callback<dyn Fn()>,
    on_toggle_normalization: Callback<dyn Fn(bool)>,
    on_toggle_notifications: Callback<dyn Fn(bool)>,
    on_toggle_discord_rpc: Callback<dyn Fn(bool)>,
    on_toggle_intercept_links: Callback<dyn Fn(bool)>,
    on_preference: Callback<dyn Fn(&'static str, bool)>,
    on_update_profile: Callback<dyn Fn(ProfileEdit)>,
}

impl Default for SettingsView {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsView {
    pub fn new() -> Self {
        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(6)
            .margin_bottom(0)
            .margin_start(20)
            .margin_end(8)
            .hexpand(true)
            .vexpand(true)
            .build();

        let header_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(14)
            .margin_end(16)
            .build();

        let spinner = gtk::Spinner::builder()
            .spinning(false)
            .valign(gtk::Align::Center)
            .build();
        header_row.append(&spinner);
        container.append(&header_row);

        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .build();
        crate::ui::smooth_scroll::attach(&scrolled);

        let form_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_end(16)
            .hexpand(true)
            .build();

        // 1. ACCOUNT SECTION (Stack: Guest View vs Connected Profile)
        let account_stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(150)
            .vhomogeneous(false)
            .build();

        // 1A. GUEST / LOGIN CARD
        let guest_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .css_classes(["account-card"])
            .build();

        let guest_header = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();

        let guest_icon = gtk::Image::builder()
            .paintable(&icons::paintable(Icon::Person, false))
            .pixel_size(44)
            .css_classes(["track-card-artwork", "artwork-placeholder"])
            .valign(gtk::Align::Center)
            .build();

        let guest_meta = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .valign(gtk::Align::Center)
            .build();

        let guest_title = gtk::Label::builder()
            .label("SoundCloud account")
            .css_classes(["player-title"])
            .halign(gtk::Align::Start)
            .build();

        let guest_badge = gtk::Label::builder()
            .label("Not signed in")
            .css_classes(["badge-guest"])
            .halign(gtk::Align::Start)
            .build();

        guest_meta.append(&guest_title);
        guest_meta.append(&guest_badge);
        guest_header.append(&guest_icon);
        guest_header.append(&guest_meta);
        guest_box.append(&guest_header);

        // Step-by-step instructions box
        let guide_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .css_classes(["login-guide-box"])
            .build();

        let guide_title = gtk::Label::builder()
            .label("How to connect")
            .css_classes(["player-title"])
            .halign(gtk::Align::Start)
            .build();

        let guide_step1 = gtk::Label::builder()
            .label("1. Log in to soundcloud.com in your web browser (Zen, Firefox, or Chromium).")
            .css_classes(["player-artist"])
            .xalign(0.0)
            .wrap(true)
            .build();

        let guide_step2 = gtk::Label::builder()
            .label("2. Open Developer Tools (F12) → Storage (or Application tab) → Cookies → https://soundcloud.com.")
            .css_classes(["player-artist"])
            .xalign(0.0)
            .wrap(true).build();

        let guide_step3 = gtk::Label::builder()
            .label("3. Copy the value of the 'oauth_token' cookie (e.g. 2-293444-10294829-xX...) and paste below.")
            .css_classes(["player-artist"])
            .xalign(0.0)
            .wrap(true).build();

        let guide_step4 = gtk::Label::builder()
            .label("Or click Auto-Detect to look for that session in this computer's browsers. Nothing is read until you do.")
            .css_classes(["player-artist"])
            .xalign(0.0)
            .wrap(true).build();

        guide_box.append(&guide_title);
        guide_box.append(&guide_step1);
        guide_box.append(&guide_step2);
        guide_box.append(&guide_step3);
        guide_box.append(&guide_step4);
        guest_box.append(&guide_box);

        // Action buttons row (Open browser & Auto-Detect)
        let helper_actions_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .build();

        let btn_open_browser = gtk::Button::builder()
            .label("Open soundcloud.com/signin")
            .css_classes(["filter-chip"])
            .tooltip_text("Opens SoundCloud login page in your default browser")
            .build();

        let btn_auto_detect = gtk::Button::builder()
            .label("Auto-Detect from browser")
            .css_classes(["filter-chip"])
            .tooltip_text("Scans local browser profiles for an active soundcloud.com oauth_token")
            .build();

        helper_actions_row.append(&btn_open_browser);
        helper_actions_row.append(&btn_auto_detect);

        // Only offered after a normal scan finds nothing and a Windows drive is mounted
        let btn_scan_windows = gtk::Button::builder()
            .label("Search mounted Windows drive")
            .css_classes(["filter-chip"])
            .tooltip_text(
                "Looks for a SoundCloud session in the browsers of your Windows installation",
            )
            .visible(false)
            .build();
        helper_actions_row.append(&btn_scan_windows);
        guest_box.append(&helper_actions_row);

        // Entry and connect button
        let oauth_entry = gtk::PasswordEntry::builder()
            .placeholder_text("Paste your SoundCloud oauth_token cookie here...")
            .css_classes(["sc-search-entry"])
            .show_peek_icon(true)
            .build();

        let btn_connect = gtk::Button::builder()
            .label("Verify & Connect Account")
            .css_classes(["filter-chip", "active"])
            .halign(gtk::Align::Start)
            .tooltip_text(
                "Verifies the token against SoundCloud /me and saves securely to system keyring",
            )
            .build();

        guest_box.append(&oauth_entry);
        guest_box.append(&btn_connect);

        // 1B. CONNECTED PROFILE CARD
        let connected_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .css_classes(["account-card"])
            .build();

        let user_header_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(16)
            .build();

        let user_avatar = gtk::Image::builder()
            .pixel_size(64)
            .paintable(&icons::paintable(Icon::Person, false))
            .css_classes(["track-card-artwork", "artwork-placeholder"])
            .valign(gtk::Align::Center)
            .build();

        let user_text_vbox = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(3)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();

        let user_name_lbl = gtk::Label::builder()
            .label("SoundCloud User")
            .css_classes(["brand-label"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let user_handle_lbl = gtk::Label::builder()
            .label("@user • Connected")
            .css_classes(["badge-connected"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        let user_meta_lbl = gtk::Label::builder()
            .label("0 followers • 0 liked tracks")
            .css_classes(["player-artist"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();

        user_text_vbox.append(&user_name_lbl);
        user_text_vbox.append(&user_handle_lbl);
        user_text_vbox.append(&user_meta_lbl);

        user_header_row.append(&user_avatar);
        user_header_row.append(&user_text_vbox);
        connected_box.append(&user_header_row);

        let connected_actions_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();

        let btn_sync = gtk::Button::builder()
            .label("Sync Personal Likes & Playlists")
            .css_classes(["filter-chip", "active"])
            .tooltip_text("Pulls your personal liked tracks and playlists from SoundCloud")
            .build();

        let btn_sign_out = gtk::Button::builder()
            .label("Sign Out / Disconnect")
            .css_classes(["filter-chip"])
            .tooltip_text("Clears saved session credentials from the system keyring")
            .build();

        connected_actions_row.append(&btn_sync);
        connected_actions_row.append(&btn_sign_out);
        connected_box.append(&connected_actions_row);

        // Profile customization section inside connected_box
        let edit_profile_title = gtk::Label::builder()
            .label("Customize SoundCloud Profile")
            .css_classes(["track-card-title"])
            .halign(gtk::Align::Start)
            .margin_top(12)
            .build();
        connected_box.append(&edit_profile_title);

        let avatar_edit_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();

        let avatar_edit_img = gtk::Image::builder()
            .pixel_size(48)
            .paintable(&icons::paintable(Icon::Person, false))
            .css_classes(["track-card-artwork", "artwork-placeholder"])
            .valign(gtk::Align::Center)
            .build();

        let btn_choose_avatar = gtk::Button::builder()
            .label("Change Avatar Image")
            .css_classes(["filter-chip"])
            .valign(gtk::Align::Center)
            .build();

        let selected_avatar_path = Rc::new(RefCell::new(None::<String>));

        avatar_edit_row.append(&avatar_edit_img);
        avatar_edit_row.append(&btn_choose_avatar);
        connected_box.append(&avatar_edit_row);

        let av_path_clone = Rc::clone(&selected_avatar_path);
        let av_img_clone = avatar_edit_img.clone();
        let cont_c = container.clone();

        btn_choose_avatar.connect_clicked(move |_| {
            let win = cont_c.root().and_downcast::<gtk::Window>();
            let dialog = gtk::FileDialog::builder()
                .title("Select New Avatar Image")
                .modal(true)
                .build();
            let av_p = Rc::clone(&av_path_clone);
            let img = av_img_clone.clone();

            dialog.open(win.as_ref(), gtk::gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res
                    && let Some(path) = file.path()
                {
                    let path_str = path.to_string_lossy().to_string();
                    img.remove_css_class("artwork-placeholder");
                    img.set_from_file(Some(&path));
                    *av_p.borrow_mut() = Some(path_str);
                }
            });
        });

        let edit_username_entry = gtk::Entry::builder()
            .placeholder_text("Display Name / Username")
            .css_classes(["sc-search-entry"])
            .build();

        let location_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .build();

        let edit_city_entry = gtk::Entry::builder()
            .placeholder_text("City (e.g. Cairo)")
            .css_classes(["sc-search-entry"])
            .hexpand(true)
            .build();

        let edit_country_entry = gtk::Entry::builder()
            .placeholder_text("Country Code (e.g. EG)")
            .css_classes(["sc-search-entry"])
            .width_request(140)
            .build();

        location_row.append(&edit_city_entry);
        location_row.append(&edit_country_entry);

        let bio_label = gtk::Label::builder()
            .label("Bio / Description:")
            .css_classes(["player-artist"])
            .halign(gtk::Align::Start)
            .build();

        let edit_bio_view = gtk::TextView::builder()
            .css_classes(["sc-search-entry"])
            .height_request(70)
            .wrap_mode(gtk::WrapMode::Word)
            .build();

        let btn_save_profile = gtk::Button::builder()
            .label("Save Profile Changes")
            .css_classes(["btn-pill-play"])
            .halign(gtk::Align::Start)
            .build();

        connected_box.append(&edit_username_entry);
        connected_box.append(&location_row);
        connected_box.append(&bio_label);
        connected_box.append(&edit_bio_view);
        connected_box.append(&btn_save_profile);

        account_stack.add_named(&guest_box, Some("guest"));
        account_stack.add_named(&connected_box, Some("connected"));
        account_stack.set_visible_child_name("guest");
        form_box.append(&account_stack);

        // 2. PREFERENCES CARD
        let prefs_group = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .css_classes(["account-card"])
            .build();
        prefs_group.append(
            &gtk::Label::builder()
                .label("Preferences")
                .css_classes(["player-title"])
                .halign(gtk::Align::Start)
                .build(),
        );
        let add_switch = |title: &str, description: &str| -> gtk::Switch {
            let (row, switch) = switch_row(title, description);
            prefs_group.append(&row);
            switch
        };

        let mut preference_switches = Vec::new();
        preference_switches.push((
            crate::app::BACKGROUND_SETTING,
            if cfg!(any(target_os = "linux", target_os = "windows")) {
                add_switch(
                    "Keep playing when the window is closed",
                    "The app moves to the system tray. Quit from there or with Ctrl+Q.",
                )
            } else {
                add_switch(
                    "Keep playing when the window is closed",
                    "Closing minimizes the window instead. Quit with Ctrl+Q.",
                )
            },
        ));
        preference_switches.push((
            crate::playback::AUTOPLAY_SETTING,
            add_switch(
                "Continue with similar tracks",
                "When the queue ends, SoundCloud picks tracks like the last one.",
            ),
        ));
        let switch_normalization = add_switch(
            "Even out loudness",
            "Makes quiet and loud tracks play at a similar volume.",
        );
        let switch_notifications = add_switch(
            "Notifications",
            "Shows the track when it changes while the app is in the background.",
        );
        let switch_discord_rpc = add_switch(
            "Show on Discord",
            "Your Discord profile shows what you are listening to.",
        );
        let (link_row, switch_intercept_links) = switch_row(
            "Open SoundCloud links here",
            "Links to soundcloud.com open in this app. Other links still open in your browser.",
        );
        #[cfg(target_os = "linux")]
        prefs_group.append(&link_row);
        #[cfg(not(target_os = "linux"))]
        let _ = link_row;
        preference_switches.push((
            crate::updates::SETTING,
            add_switch(
                "Tell me about new versions",
                "Asks GitHub once a day whether there is a newer release.",
            ),
        ));
        #[cfg(target_os = "windows")]
        preference_switches.push((
            crate::crash::GRAPHICS_CARD_SETTING,
            add_switch(
                "Draw with the graphics card",
                "Can be smoother on large screens. Turn it off if windows get black borders. \
                 Applies after a restart.",
            ),
        ));
        form_box.append(&prefs_group);

        // 3. ADVANCED: CLIENT ID & API SETTINGS CARD
        let cid_group = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .css_classes(["account-card"])
            .build();

        let cid_title = gtk::Label::builder()
            .label("SoundCloud client ID")
            .css_classes(["player-title"])
            .halign(gtk::Align::Start)
            .build();

        let cid_desc = gtk::Label::builder()
            .label("Identifies the app to SoundCloud. It is found automatically; only change it if nothing loads.")
            .css_classes(["player-artist"])
            .xalign(0.0)
            .wrap(true).build();

        let client_id_entry = gtk::Entry::builder()
            .placeholder_text("Client ID")
            .css_classes(["sc-search-entry"])
            .build();

        let cid_btn_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .build();

        let btn_save_cid = gtk::Button::builder()
            .label("Save")
            .css_classes(["filter-chip"])
            .build();

        let btn_discover_cid = gtk::Button::builder()
            .label("Find it again")
            .css_classes(["filter-chip"])
            .build();

        cid_btn_row.append(&btn_save_cid);
        cid_btn_row.append(&btn_discover_cid);

        cid_group.append(&cid_title);
        cid_group.append(&cid_desc);
        cid_group.append(&client_id_entry);
        cid_group.append(&cid_btn_row);

        // STORAGE & CACHE CARD
        let cache_group = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .css_classes(["account-card"])
            .build();

        let cache_title = gtk::Label::builder()
            .label("Saved covers")
            .css_classes(["player-title"])
            .halign(gtk::Align::Start)
            .build();

        let cache_desc = gtk::Label::builder()
            .label("Covers are kept on this computer so lists open faster. Clearing them frees space; they load again when needed.")
            .css_classes(["player-artist"])
            .xalign(0.0)
            .wrap(true).build();

        let btn_clear_cache = gtk::Button::builder()
            .label("Clear covers")
            .css_classes(["filter-chip"])
            .halign(gtk::Align::Start)
            .build();

        cache_group.append(&cache_title);
        cache_group.append(&cache_desc);
        cache_group.append(&btn_clear_cache);

        let advanced_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .build();
        advanced_box.append(&cid_group);
        advanced_box.append(&cache_group);
        let advanced = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .child(&advanced_box)
            .build();
        let btn_advanced =
            crate::ui::icon_label_button(Icon::Expand, false, "Advanced", &["filter-chip"]);
        btn_advanced.set_halign(gtk::Align::Start);
        {
            let advanced = advanced.clone();
            btn_advanced.connect_clicked(move |button| {
                let open = !advanced.reveals_child();
                advanced.set_reveal_child(open);
                let icon = if open { Icon::Remove } else { Icon::Expand };
                crate::ui::set_icon_label(button, icon, false, "Advanced");
            });
        }
        form_box.append(&btn_advanced);
        form_box.append(&advanced);

        // Status Feedback Banner
        let status_label = gtk::Label::builder()
            .visible(false)
            .css_classes(["player-artist"])
            .halign(gtk::Align::Start)
            .wrap(true)
            .build();
        form_box.append(&status_label);
        let version_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_bottom(14)
            .build();
        version_row.append(
            &gtk::Label::builder()
                .label(format!("SoundCloud version {}", crate::updates::VERSION))
                .css_classes(["player-artist"])
                .build(),
        );
        let btn_updates = gtk::Button::builder()
            .label("Check for updates")
            .css_classes(["filter-chip"])
            .valign(gtk::Align::Center)
            .build();
        version_row.append(&btn_updates);
        let update_status = gtk::Label::builder()
            .css_classes(["player-artist"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        version_row.append(&update_status);
        form_box.append(&version_row);

        scrolled.set_child(Some(&form_box));
        container.append(&scrolled);

        // Wiring Callbacks
        let on_connect_token: Callback<dyn Fn(String)> = Rc::new(RefCell::new(None));
        let on_auto_detect_cookie: Callback<dyn Fn()> = Rc::new(RefCell::new(None));
        let on_sign_out: Callback<dyn Fn()> = Rc::new(RefCell::new(None));
        let on_sync_library: Callback<dyn Fn()> = Rc::new(RefCell::new(None));
        let on_save_cid: Callback<dyn Fn(String)> = Rc::new(RefCell::new(None));
        let on_discover_cid: Callback<dyn Fn()> = Rc::new(RefCell::new(None));
        let on_clear_cache: Callback<dyn Fn()> = Rc::new(RefCell::new(None));

        // Connect button
        let conn_cb = Rc::clone(&on_connect_token);
        let oauth_c = oauth_entry.clone();
        btn_connect.connect_clicked(move |_| {
            let tok = oauth_c.text().trim().to_string();
            if !tok.is_empty()
                && let Some(ref cb) = *conn_cb.borrow()
            {
                cb(tok);
            }
        });

        // Open browser button
        btn_open_browser.connect_clicked(move |_| {
            let _ = gtk::gio::AppInfo::launch_default_for_uri(
                "https://soundcloud.com/signin",
                None::<&gtk::gio::AppLaunchContext>,
            );
        });

        // Auto-detect button
        let auto_cb = Rc::clone(&on_auto_detect_cookie);
        btn_auto_detect.connect_clicked(move |_| {
            if let Some(ref cb) = *auto_cb.borrow() {
                cb();
            }
        });

        // Sign out button
        let sign_out_cb = Rc::clone(&on_sign_out);
        btn_sign_out.connect_clicked(move |_| {
            if let Some(ref cb) = *sign_out_cb.borrow() {
                cb();
            }
        });

        // Sync button
        let sync_cb = Rc::clone(&on_sync_library);
        btn_sync.connect_clicked(move |_| {
            if let Some(ref cb) = *sync_cb.borrow() {
                cb();
            }
        });

        // Save CID
        let save_cid_cb = Rc::clone(&on_save_cid);
        let cid_c = client_id_entry.clone();
        btn_save_cid.connect_clicked(move |_| {
            let cid = cid_c.text().trim().to_string();
            if !cid.is_empty()
                && let Some(ref cb) = *save_cid_cb.borrow()
            {
                cb(cid);
            }
        });

        // Discover CID
        let disc_cid_cb = Rc::clone(&on_discover_cid);
        btn_discover_cid.connect_clicked(move |_| {
            if let Some(ref cb) = *disc_cid_cb.borrow() {
                cb();
            }
        });

        // Clear cache
        let clear_c_cb = Rc::clone(&on_clear_cache);
        btn_clear_cache.connect_clicked(move |_| {
            if let Some(ref cb) = *clear_c_cb.borrow() {
                cb();
            }
        });

        // Profile update
        let on_update_profile: Callback<dyn Fn(ProfileEdit)> = Rc::new(RefCell::new(None));
        let update_p_cb = Rc::clone(&on_update_profile);
        let u_entry_c = edit_username_entry.clone();
        let city_e_c = edit_city_entry.clone();
        let ctry_e_c = edit_country_entry.clone();
        let bio_v_c = edit_bio_view.clone();
        let av_path_sub = Rc::clone(&selected_avatar_path);

        btn_save_profile.connect_clicked(move |_| {
            let username = u_entry_c.text().trim().to_string();
            if !username.is_empty() {
                let city = {
                    let c = city_e_c.text().trim().to_string();
                    if c.is_empty() { None } else { Some(c) }
                };
                let country = {
                    let co = ctry_e_c.text().trim().to_string();
                    // The API expects an ISO 3166 two-letter code
                    let is_code = co.len() == 2 && co.chars().all(|c| c.is_ascii_alphabetic());
                    is_code.then(|| co.to_ascii_uppercase())
                };
                let bio = {
                    let buffer = bio_v_c.buffer();
                    let start = buffer.start_iter();
                    let end = buffer.end_iter();
                    let t = buffer.text(&start, &end, false).trim().to_string();
                    if t.is_empty() { None } else { Some(t) }
                };
                let avatar = av_path_sub.borrow().clone();

                if let Some(ref cb) = *update_p_cb.borrow() {
                    cb(ProfileEdit {
                        username,
                        bio,
                        city,
                        country_code: country,
                        avatar_path: avatar,
                    });
                }
            }
        });

        // Preferences callbacks
        let updating_switches = Rc::new(std::cell::Cell::new(false));
        let on_toggle_normalization: Callback<dyn Fn(bool)> = Rc::new(RefCell::new(None));
        let on_toggle_notifications: Callback<dyn Fn(bool)> = Rc::new(RefCell::new(None));
        let on_toggle_discord_rpc: Callback<dyn Fn(bool)> = Rc::new(RefCell::new(None));
        let on_toggle_intercept_links: Callback<dyn Fn(bool)> = Rc::new(RefCell::new(None));

        let norm_cb = Rc::clone(&on_toggle_normalization);
        let upd_norm = Rc::clone(&updating_switches);
        switch_normalization.connect_state_set(move |_, state| {
            if !upd_norm.get()
                && let Some(ref cb) = *norm_cb.borrow()
            {
                cb(state);
            }
            glib::Propagation::Proceed
        });

        let notif_pref_cb = Rc::clone(&on_toggle_notifications);
        let upd_notif = Rc::clone(&updating_switches);
        switch_notifications.connect_state_set(move |_, state| {
            if !upd_notif.get()
                && let Some(ref cb) = *notif_pref_cb.borrow()
            {
                cb(state);
            }
            glib::Propagation::Proceed
        });

        let rpc_pref_cb = Rc::clone(&on_toggle_discord_rpc);
        let upd_rpc = Rc::clone(&updating_switches);
        switch_discord_rpc.connect_state_set(move |_, state| {
            if !upd_rpc.get()
                && let Some(ref cb) = *rpc_pref_cb.borrow()
            {
                cb(state);
            }
            glib::Propagation::Proceed
        });

        let link_pref_cb = Rc::clone(&on_toggle_intercept_links);
        let upd_link = Rc::clone(&updating_switches);
        switch_intercept_links.connect_state_set(move |_, state| {
            if !upd_link.get()
                && let Some(ref cb) = *link_pref_cb.borrow()
            {
                cb(state);
            }
            glib::Propagation::Proceed
        });

        let on_preference: Callback<dyn Fn(&'static str, bool)> = Rc::new(RefCell::new(None));
        for (key, switch) in &preference_switches {
            let (key, changed) = (*key, Rc::clone(&on_preference));
            let updating = Rc::clone(&updating_switches);
            switch.connect_state_set(move |_, state| {
                if !updating.get()
                    && let Some(ref cb) = *changed.borrow()
                {
                    cb(key, state);
                }
                glib::Propagation::Proceed
            });
        }

        Self {
            container,
            btn_updates,
            update_status,
            account_stack,
            guest_box,
            connected_box,
            user_avatar,
            user_name_lbl,
            user_handle_lbl,
            user_meta_lbl,
            oauth_entry,
            btn_open_browser,
            btn_auto_detect,
            btn_scan_windows,
            btn_connect,
            btn_sync,
            btn_sign_out,
            avatar_edit_img,
            btn_choose_avatar,
            selected_avatar_path,
            edit_username_entry,
            edit_city_entry,
            edit_country_entry,
            edit_bio_view,
            btn_save_profile,
            client_id_entry,
            btn_save_cid,
            btn_discover_cid,
            btn_clear_cache,
            switch_normalization,
            switch_notifications,
            switch_discord_rpc,
            switch_intercept_links,
            preference_switches,
            status_label,
            spinner,
            updating_switches,
            on_connect_token,
            on_auto_detect_cookie,
            on_sign_out,
            on_sync_library,
            on_save_cid,
            on_discover_cid,
            on_clear_cache,
            on_toggle_normalization,
            on_toggle_notifications,
            on_toggle_discord_rpc,
            on_toggle_intercept_links,
            on_preference,
            on_update_profile,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.container
    }

    pub fn set_user_profile(&self, user: Option<&UserProfile>) {
        if let Some(u) = user {
            self.user_name_lbl.set_label(&u.username);
            let handle = u.permalink.as_deref().unwrap_or(&u.username);
            self.user_handle_lbl
                .set_label(&format!("@{} • Connected", handle));

            let followers = format_count(u.followers_count.unwrap_or(0));
            let likes = format_count(u.likes_count.unwrap_or(0));
            let loc = u
                .display_location()
                .unwrap_or_else(|| "SoundCloud".to_string());
            self.user_meta_lbl.set_label(&format!(
                "{} • {} followers • {} liked tracks",
                loc, followers, likes
            ));

            crate::ui::image_loader::load_into_image(
                &self.user_avatar,
                u.avatar_url.as_deref(),
                Icon::Person,
            );

            // Populate profile edit form
            self.edit_username_entry.set_text(&u.username);
            self.edit_city_entry
                .set_text(u.city.as_deref().unwrap_or(""));
            self.edit_country_entry
                .set_text(u.country_code.as_deref().unwrap_or(""));
            self.edit_bio_view
                .buffer()
                .set_text(u.description.as_deref().unwrap_or(""));
            crate::ui::image_loader::load_into_image(
                &self.avatar_edit_img,
                u.avatar_url.as_deref(),
                Icon::Person,
            );

            self.account_stack.set_visible_child_name("connected");
        } else {
            self.oauth_entry.set_text("");
            self.account_stack.set_visible_child_name("guest");
        }
    }

    pub fn set_client_id(&self, cid: &str) {
        self.client_id_entry.set_text(cid);
    }

    pub fn set_token_input(&self, tok: &str) {
        self.oauth_entry.set_text(tok);
    }

    pub fn set_status(&self, status: &str, is_error: bool) {
        self.status_label.set_label(status);
        self.status_label.set_visible(!status.is_empty());
        if is_error {
            self.status_label.add_css_class("brand-accent");
        } else {
            self.status_label.remove_css_class("brand-accent");
        }
    }

    pub fn set_loading(&self, loading: bool) {
        self.spinner.set_spinning(loading);
    }

    pub fn connect_token<F: Fn(String) + 'static>(&self, f: F) {
        *self.on_connect_token.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_auto_detect<F: Fn() + 'static>(&self, f: F) {
        *self.on_auto_detect_cookie.borrow_mut() = Some(Box::new(f));
    }

    pub fn offer_windows_scan(&self, offer: bool) {
        self.btn_scan_windows.set_visible(offer);
    }

    pub fn connect_scan_windows<F: Fn() + 'static>(&self, f: F) {
        self.btn_scan_windows.connect_clicked(move |_| f());
    }

    pub fn connect_sign_out<F: Fn() + 'static>(&self, f: F) {
        *self.on_sign_out.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_sync_library<F: Fn() + 'static>(&self, f: F) {
        *self.on_sync_library.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_save_cid<F: Fn(String) + 'static>(&self, f: F) {
        *self.on_save_cid.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_discover_cid<F: Fn() + 'static>(&self, f: F) {
        *self.on_discover_cid.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_clear_cache<F: Fn() + 'static>(&self, f: F) {
        *self.on_clear_cache.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_check_updates(&self, f: impl Fn() + 'static) {
        self.btn_updates.connect_clicked(move |_| f());
    }

    /// Shows the result of looking for updates, or that it is going on.
    pub fn set_update_status(&self, text: &str, busy: bool) {
        self.update_status.set_label(text);
        self.btn_updates.set_sensitive(!busy);
    }

    pub fn set_preference(&self, key: &str, active: bool) {
        self.updating_switches.set(true);
        for (name, switch) in &self.preference_switches {
            if *name == key {
                switch.set_active(active);
                switch.set_state(active);
            }
        }
        self.updating_switches.set(false);
    }

    pub fn connect_preference<F: Fn(&'static str, bool) + 'static>(&self, f: F) {
        *self.on_preference.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_audio_normalization(&self, active: bool) {
        self.updating_switches.set(true);
        self.switch_normalization.set_active(active);
        self.switch_normalization.set_state(active);
        self.updating_switches.set(false);
    }

    pub fn set_desktop_notifications(&self, active: bool) {
        self.updating_switches.set(true);
        self.switch_notifications.set_active(active);
        self.switch_notifications.set_state(active);
        self.updating_switches.set(false);
    }

    pub fn set_discord_rpc(&self, active: bool) {
        self.updating_switches.set(true);
        self.switch_discord_rpc.set_active(active);
        self.switch_discord_rpc.set_state(active);
        self.updating_switches.set(false);
    }

    pub fn set_intercept_links(&self, active: bool) {
        self.updating_switches.set(true);
        self.switch_intercept_links.set_active(active);
        self.switch_intercept_links.set_state(active);
        self.updating_switches.set(false);
    }

    pub fn connect_audio_normalization<F: Fn(bool) + 'static>(&self, f: F) {
        *self.on_toggle_normalization.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_desktop_notifications<F: Fn(bool) + 'static>(&self, f: F) {
        *self.on_toggle_notifications.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_discord_rpc<F: Fn(bool) + 'static>(&self, f: F) {
        *self.on_toggle_discord_rpc.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_intercept_links<F: Fn(bool) + 'static>(&self, f: F) {
        *self.on_toggle_intercept_links.borrow_mut() = Some(Box::new(f));
    }

    pub fn connect_update_profile<F: Fn(ProfileEdit) + 'static>(&self, f: F) {
        *self.on_update_profile.borrow_mut() = Some(Box::new(f));
    }
}
