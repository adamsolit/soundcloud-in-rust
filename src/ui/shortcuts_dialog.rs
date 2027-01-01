use gtk::prelude::*;
use gtk4 as gtk;

pub fn show_shortcuts_dialog(parent: &impl IsA<gtk::Window>) {
    let dialog = gtk::ShortcutsWindow::builder()
        .modal(true)
        .transient_for(parent)
        .build();
    crate::ui::play_key::attach(&dialog);

    let section = gtk::ShortcutsSection::builder()
        .section_name("shortcuts")
        .build();

    // 1. Playback & Transport Group
    let group_playback = gtk::ShortcutsGroup::builder()
        .title("Playback & Transport")
        .build();

    let sc_play = gtk::ShortcutsShortcut::builder()
        .title("Play / Pause")
        .accelerator("space")
        .build();

    let sc_seek_bwd = gtk::ShortcutsShortcut::builder()
        .title("Seek 5 seconds backward")
        .accelerator("Left")
        .build();

    let sc_seek_fwd = gtk::ShortcutsShortcut::builder()
        .title("Seek 5 seconds forward")
        .accelerator("Right")
        .build();

    let sc_next = gtk::ShortcutsShortcut::builder()
        .title("Next Track")
        .accelerator("<Shift>N")
        .build();

    let sc_prev = gtk::ShortcutsShortcut::builder()
        .title("Previous Track")
        .accelerator("<Shift>P")
        .build();

    let sc_vol_up = gtk::ShortcutsShortcut::builder()
        .title("Volume Up (+5%)")
        .accelerator("Up")
        .build();

    let sc_vol_down = gtk::ShortcutsShortcut::builder()
        .title("Volume Down (-5%)")
        .accelerator("Down")
        .build();

    let sc_mute = gtk::ShortcutsShortcut::builder()
        .title("Mute / Unmute")
        .accelerator("m")
        .build();

    let sc_bookmark = gtk::ShortcutsShortcut::builder()
        .title("Add Named Bookmark at Current Timestamp")
        .accelerator("b")
        .build();

    group_playback.append(&sc_play);
    group_playback.append(&sc_seek_bwd);
    group_playback.append(&sc_seek_fwd);
    group_playback.append(&sc_next);
    group_playback.append(&sc_prev);
    group_playback.append(&sc_vol_up);
    group_playback.append(&sc_vol_down);
    group_playback.append(&sc_mute);
    group_playback.append(&sc_bookmark);

    // 2. Navigation & Layout Group
    let group_nav = gtk::ShortcutsGroup::builder()
        .title("Navigation & Layout")
        .build();

    let sc_search = gtk::ShortcutsShortcut::builder()
        .title("Focus Search")
        .accelerator("<Ctrl>F")
        .build();

    let sc_sidebar = gtk::ShortcutsShortcut::builder()
        .title("Toggle Sidebar (Collapse / Expand)")
        .accelerator("<Ctrl>B")
        .build();

    let sc_mini = gtk::ShortcutsShortcut::builder()
        .title("Toggle Compact Mini-Player")
        .accelerator("<Ctrl>M")
        .build();

    let sc_back = gtk::ShortcutsShortcut::builder()
        .title("Back (or the side mouse button)")
        .accelerator("<Alt>Left")
        .build();

    let sc_forward = gtk::ShortcutsShortcut::builder()
        .title("Forward (or the other side mouse button)")
        .accelerator("<Alt>Right")
        .build();

    let sc_close = gtk::ShortcutsShortcut::builder()
        .title("Dismiss / Go Back to Previous View")
        .accelerator("<Ctrl>W")
        .build();

    let sc_help = gtk::ShortcutsShortcut::builder()
        .title("Keyboard Shortcuts Cheat Sheet")
        .accelerator("F1")
        .build();

    let sc_quit = gtk::ShortcutsShortcut::builder()
        .title("Quit Application")
        .accelerator("<Ctrl>Q")
        .build();

    group_nav.append(&sc_search);
    group_nav.append(&sc_sidebar);
    group_nav.append(&sc_mini);
    group_nav.append(&sc_back);
    group_nav.append(&sc_forward);
    group_nav.append(&sc_close);
    group_nav.append(&sc_help);
    group_nav.append(&sc_quit);

    section.append(&group_playback);
    section.append(&group_nav);
    dialog.set_child(Some(&section));

    dialog.present();
}
