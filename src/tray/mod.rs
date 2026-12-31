//! The icon in the system tray, shown while the app may run without a window.

use crate::mpris::MprisCommand;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Tray;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{Tray, notify, remove};

/// Menu entries by id; ids start at 1 because 0 is the menu itself.
const MENU: [Option<(&str, MprisCommand)>; 6] = [
    Some(("Show SoundCloud", MprisCommand::Raise)),
    Some(("Play / Pause", MprisCommand::PlayPause)),
    Some(("Next Track", MprisCommand::Next)),
    Some(("Previous Track", MprisCommand::Previous)),
    None,
    Some(("Quit", MprisCommand::Quit)),
];
