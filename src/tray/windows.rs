//! The tray icon and the track notifications on Windows.
//!
//! Windows ties the two together: a notification always belongs to a tray icon. GLib's own
//! notifications do nothing here, so without the tray setting the icon is only there while a
//! notification is. Everything happens on one thread with a hidden window, which is where Windows
//! reports clicks.

use anyhow::{Result, anyhow};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use tokio::sync::mpsc::UnboundedSender;
use tracing::{info, warn};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::MENU;
use crate::mpris::MprisCommand;

const ICON_ID: u32 = 1;
/// Something happened to the icon.
const WM_ICON: u32 = WM_APP + 1;
/// Requests are waiting.
const WM_REQUEST: u32 = WM_APP + 2;
/// The icon was chosen with the keyboard (`NIN_KEYSELECT`).
const KEY_SELECT: u32 = NIN_SELECT | 1;
/// How long a notification may need the icon.
const NOTIFICATION_MS: u32 = 12_000;
const NOTIFICATION_TIMER: usize = 1;

enum Request {
    Pin(bool),
    Tip(String),
    Notify(String, String),
}

struct IconThread {
    requests: Sender<Request>,
    /// An `HWND`, kept as a number because pointers can't be shared between threads.
    window: isize,
}

static THREAD: OnceLock<Option<IconThread>> = OnceLock::new();
static COMMANDS: OnceLock<UnboundedSender<MprisCommand>> = OnceLock::new();
static PINNED_AND_SHOWN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub struct Tray;

impl Tray {
    pub async fn start(commands: UnboundedSender<MprisCommand>) -> Result<Self> {
        send(&commands, Request::Pin(true)).ok_or_else(|| anyhow!("no tray window"))?;
        Ok(Self)
    }

    pub fn is_shown(&self) -> bool {
        PINNED_AND_SHOWN.load(Ordering::Relaxed)
    }

    pub async fn set_playing(&self, text: String) {
        if let Some(commands) = COMMANDS.get() {
            send(commands, Request::Tip(text));
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if let Some(commands) = COMMANDS.get() {
            send(commands, Request::Pin(false));
        }
    }
}

/// Shows a notification. Choosing it brings the window back.
pub fn notify(commands: &UnboundedSender<MprisCommand>, title: &str, body: &str) {
    send(commands, Request::Notify(title.into(), body.into()));
}

/// Takes the icon away before the app exits. Windows would leave it until the pointer passes over.
pub fn remove() {
    if let Some(Some(thread)) = THREAD.get() {
        let data = icon_data(thread.window as HWND);
        // SAFETY: `data` is complete and outlives the call
        unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
    }
}

fn send(commands: &UnboundedSender<MprisCommand>, request: Request) -> Option<()> {
    let _ = COMMANDS.set(commands.clone());
    let thread = THREAD.get_or_init(start_thread).as_ref()?;
    thread.requests.send(request).ok()?;
    // SAFETY: posting to a window that is gone fails without harm
    unsafe { PostMessageW(thread.window as HWND, WM_REQUEST, 0, 0) };
    Some(())
}

fn start_thread() -> Option<IconThread> {
    let (requests, waiting) = channel();
    let (ready, window) = channel();
    std::thread::spawn(move || run(waiting, ready));
    match window.recv() {
        Ok(window) if window != 0 => Some(IconThread { requests, window }),
        _ => {
            warn!("Could not create the window behind the tray icon");
            None
        }
    }
}

fn run(requests: Receiver<Request>, ready: Sender<isize>) {
    let class = wide("CloudPulseTrayWindow");
    // SAFETY: plain window setup; every pointer outlives the call it is passed to
    unsafe {
        let instance = GetModuleHandleW(null());
        let window_class = WNDCLASSW {
            lpfnWndProc: Some(handle_message),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&window_class);
        // Not a message-only window: those don't hear about the taskbar restarting
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if !window.is_null() {
            let state = State {
                requests,
                small_icon: load_icon(SM_CXSMICON, SM_CYSMICON),
                large_icon: load_icon(SM_CXICON, SM_CYICON),
                taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                tip: String::new(),
                pinned: false,
                added: false,
            };
            STATE.with(|slot| *slot.borrow_mut() = Some(state));
        }
        let _ = ready.send(window as isize);
        if window.is_null() {
            return;
        }
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// The app's icon from the program file, where `build.rs` puts it, or a generic one.
fn load_icon(width: SYSTEM_METRICS_INDEX, height: SYSTEM_METRICS_INDEX) -> HICON {
    // SAFETY: resource 1 is a number passed as a pointer, as the API asks for
    unsafe {
        let icon = LoadImageW(
            GetModuleHandleW(null()),
            1 as _,
            IMAGE_ICON,
            GetSystemMetrics(width),
            GetSystemMetrics(height),
            LR_DEFAULTCOLOR,
        );
        if icon.is_null() {
            LoadIconW(null_mut(), IDI_APPLICATION)
        } else {
            icon
        }
    }
}

struct State {
    requests: Receiver<Request>,
    small_icon: HICON,
    large_icon: HICON,
    taskbar_created: u32,
    tip: String,
    /// The tray setting is on.
    pinned: bool,
    added: bool,
}

impl State {
    fn handle_requests(&mut self, window: HWND) {
        while let Ok(request) = self.requests.try_recv() {
            match request {
                Request::Pin(pinned) => {
                    self.pinned = pinned;
                    if pinned {
                        self.add(window);
                    } else {
                        self.remove_if_unused(window);
                    }
                }
                Request::Tip(tip) => {
                    self.tip = tip;
                    if self.added {
                        let mut data = icon_data(window);
                        data.uFlags = NIF_TIP | NIF_SHOWTIP;
                        fill(&mut data.szTip, self.tip_text());
                        call(NIM_MODIFY, &data);
                    }
                }
                Request::Notify(title, body) => self.notify(window, &title, &body),
            }
            self.publish();
        }
    }

    fn tip_text(&self) -> &str {
        if self.tip.is_empty() {
            "SoundCloud"
        } else {
            &self.tip
        }
    }

    fn add(&mut self, window: HWND) {
        if self.added {
            return;
        }
        let mut data = icon_data(window);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = WM_ICON;
        data.hIcon = self.small_icon;
        fill(&mut data.szTip, self.tip_text());
        self.added = call(NIM_ADD, &data);
        if self.added {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            call(NIM_SETVERSION, &data);
            info!("Tray icon added");
        } else {
            warn!("Windows did not take the tray icon");
        }
    }

    fn remove_if_unused(&mut self, window: HWND) {
        if self.added && !self.pinned {
            call(NIM_DELETE, &icon_data(window));
            self.added = false;
        }
    }

    fn notify(&mut self, window: HWND, title: &str, body: &str) {
        self.add(window);
        if !self.added {
            return;
        }
        let mut data = icon_data(window);
        data.uFlags = NIF_INFO;
        // Silent, because it announces music
        data.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        data.hBalloonIcon = self.large_icon;
        fill(&mut data.szInfoTitle, title);
        // Without text Windows would show nothing
        fill(&mut data.szInfo, if body.is_empty() { " " } else { body });
        call(NIM_MODIFY, &data);
        // SAFETY: a timer on our own window; setting it again restarts it
        unsafe { SetTimer(window, NOTIFICATION_TIMER, NOTIFICATION_MS, None) };
    }

    fn publish(&self) {
        PINNED_AND_SHOWN.store(self.pinned && self.added, Ordering::Relaxed);
    }
}

unsafe extern "system" fn handle_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Windows may call back in the middle of a call made below, hence `try_borrow_mut`
    let with_state = |work: &dyn Fn(&mut State)| {
        STATE.with(|slot| {
            if let Ok(mut slot) = slot.try_borrow_mut()
                && let Some(state) = slot.as_mut()
            {
                work(state);
                state.publish();
            }
        });
    };
    match message {
        WM_REQUEST => with_state(&|state| state.handle_requests(window)),
        WM_ICON => handle_icon(window, wparam, lparam),
        WM_TIMER if wparam == NOTIFICATION_TIMER => {
            // SAFETY: our own window and timer
            unsafe { KillTimer(window, NOTIFICATION_TIMER) };
            with_state(&|state| state.remove_if_unused(window));
        }
        _ => {
            // The taskbar restarted and forgot every icon
            with_state(&|state| {
                if message == state.taskbar_created && state.added {
                    state.added = false;
                    if state.pinned {
                        state.add(window);
                    }
                }
            });
            // SAFETY: passes on exactly what was received
            return unsafe { DefWindowProcW(window, message, wparam, lparam) };
        }
    }
    0
}

/// The event is in the low half of `lparam`, the pointer's position in `wparam`.
fn handle_icon(window: HWND, wparam: WPARAM, lparam: LPARAM) {
    let command = match lparam as u32 & 0xffff {
        NIN_SELECT | KEY_SELECT | NIN_BALLOONUSERCLICK => Some(MprisCommand::Raise),
        WM_MBUTTONUP => Some(MprisCommand::PlayPause),
        WM_CONTEXTMENU => {
            // Signed: a screen left of or above the main one has negative positions
            let x = i32::from(wparam as u16 as i16);
            let y = i32::from((wparam >> 16) as u16 as i16);
            choose_from_menu(window, x, y)
        }
        _ => None,
    };
    if let (Some(command), Some(commands)) = (command, COMMANDS.get()) {
        let _ = commands.send(command);
    }
}

fn choose_from_menu(window: HWND, x: i32, y: i32) -> Option<MprisCommand> {
    // SAFETY: the menu is created, used and destroyed here
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        for (index, entry) in MENU.iter().enumerate() {
            match entry {
                Some((label, _)) => {
                    AppendMenuW(menu, MF_STRING, index + 1, wide(label).as_ptr());
                }
                None => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
            }
        }
        // Without these two the menu would stay open after a click elsewhere
        SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, x, y, 0, window, null());
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        chosen
    };
    let index = usize::try_from(chosen).ok()?.checked_sub(1)?;
    MENU.get(index)?
        .as_ref()
        .map(|(_, command)| command.clone())
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_ID,
        ..Default::default()
    }
}

fn call(action: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> bool {
    // SAFETY: `data` is complete and outlives the call
    unsafe { Shell_NotifyIconW(action, data) != 0 }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Copies as many whole characters as fit, leaving room for the closing zero.
fn fill(target: &mut [u16], text: &str) {
    target.fill(0);
    let mut used = 0;
    for character in text.chars() {
        let mut units = [0; 2];
        let units = character.encode_utf16(&mut units);
        if used + units.len() >= target.len() {
            break;
        }
        target[used..used + units.len()].copy_from_slice(units);
        used += units.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_between_characters() {
        let mut target = [9u16; 5];
        fill(&mut target, "abc🎵");
        assert_eq!(target, [97, 98, 99, 0, 0]);
        fill(&mut target, "ليلة");
        assert_eq!(String::from_utf16_lossy(&target[..4]), "ليلة");
        assert_eq!(target[4], 0);
    }
}
