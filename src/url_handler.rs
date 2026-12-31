#[cfg(target_os = "linux")]
use anyhow::{Result, ensure};
#[cfg(target_os = "linux")]
use std::path::PathBuf;

/// Setting that remembers whether SoundCloud links should open in the app.
pub const LINK_SETTING: &str = "open_links_in_app";

pub fn is_soundcloud_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.starts_with("soundcloud://") {
        return true;
    }
    if let Ok(parsed) = url::Url::parse(trimmed)
        && let Some(host) = parsed.host_str()
    {
        let h = host.to_ascii_lowercase();
        if h == "on.soundcloud.com" {
            return parsed.path().trim_matches('/').len() >= 2;
        }
        if h == "soundcloud.com" || h == "www.soundcloud.com" || h == "m.soundcloud.com" {
            let first_seg = parsed
                .path()
                .trim_start_matches('/')
                .split('/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if first_seg.is_empty() {
                return false;
            }
            const WEB_ONLY_PREFIXES: &[&str] = &[
                "signin",
                "login",
                "logout",
                "signup",
                "settings",
                "pages",
                "terms-of-use",
                "oauth",
                "connect",
                "imprint",
                "mobile",
                "jobs",
                "pro",
                "go",
                "apps",
                "discover",
                "stream",
                "feed",
                "notifications",
                "messages",
                "upload",
                "you",
                "search",
                "charts",
                "stations",
            ];
            return !WEB_ONLY_PREFIXES.contains(&first_seg.as_str());
        }
    }
    false
}

#[cfg(target_os = "linux")]
pub fn is_app_running_in_background() -> bool {
    // Check if org.cloudpulse.SoundCloud owns its session D-Bus name
    if let Ok(out) = std::process::Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.DBus",
            "--object-path",
            "/org/freedesktop/DBus",
            "--method",
            "org.freedesktop.DBus.NameHasOwner",
            "org.cloudpulse.SoundCloud",
        ])
        .output()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        return stdout.contains("true");
    }
    false
}

#[cfg(target_os = "linux")]
fn router_desktop_name() -> &'static str {
    "soundcloud-url-router.desktop"
}

#[cfg(target_os = "linux")]
fn fallback_browser_file() -> PathBuf {
    crate::paths::config_dir().join("fallback_browser.txt")
}

#[cfg(target_os = "linux")]
fn query_xdg_default_https() -> Option<String> {
    let out = std::process::Command::new("xdg-mime")
        .args(["query", "default", "x-scheme-handler/https"])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

#[cfg(target_os = "linux")]
fn applications_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("~/.local/share"))
        .join("applications")
}

/// Whether the system currently sends web links to this app. Browsers can take that over at any
/// time, so the user's choice is stored separately under [`LINK_SETTING`].
#[cfg(target_os = "linux")]
pub fn is_linux_web_link_interception_enabled() -> bool {
    query_xdg_default_https().as_deref() == Some(router_desktop_name())
        && applications_dir().join(router_desktop_name()).exists()
}

/// Linux reports a replaced binary as "/path/app (deleted)". After an update the new one is at the
/// same path, and writing the suffix into the router would break every web link.
#[cfg(target_os = "linux")]
fn strip_deleted_suffix(exe: &str) -> &str {
    exe.strip_suffix(" (deleted)").unwrap_or(exe)
}

#[cfg(target_os = "linux")]
pub fn get_fallback_browser_desktop() -> String {
    if let Ok(saved) = std::fs::read_to_string(fallback_browser_file()) {
        let s = saved.trim().to_string();
        if !s.is_empty() && s != router_desktop_name() {
            return s;
        }
    }
    for candidate in [
        "helium.desktop",
        "zen.desktop",
        "app.zen_browser.zen.desktop",
        "zen-browser.desktop",
        "firefox.desktop",
        "chromium.desktop",
        "google-chrome.desktop",
        "brave-browser.desktop",
    ] {
        let user_path = dirs::data_dir()
            .map(|d| d.join("applications").join(candidate))
            .unwrap_or_default();
        let sys_path = PathBuf::from("/usr/share/applications").join(candidate);
        if user_path.exists() || sys_path.exists() {
            return candidate.to_string();
        }
    }
    "firefox.desktop".to_string()
}

#[cfg(target_os = "linux")]
pub fn set_linux_web_link_interception(enabled: bool) -> Result<()> {
    let app_dir = applications_dir();
    std::fs::create_dir_all(&app_dir)?;
    let router_path = app_dir.join(router_desktop_name());

    if enabled {
        if let Some(current) = query_xdg_default_https()
            && current != router_desktop_name()
        {
            let cfg_dir = crate::paths::config_dir();
            let _ = std::fs::create_dir_all(&cfg_dir);
            let _ = std::fs::write(fallback_browser_file(), format!("{}\n", current));
        }
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("soundcloud"));
        let content = format!(
            "[Desktop Entry]\n\
             Name=SoundCloud Link Router\n\
             Comment=Opens SoundCloud links in the running SoundCloud app and forwards other URLs to your browser\n\
             Exec={} --handle-url %u\n\
             Icon=soundcloud\n\
             NoDisplay=true\n\
             Terminal=false\n\
             Type=Application\n\
             MimeType=x-scheme-handler/http;x-scheme-handler/https;\n",
            strip_deleted_suffix(&exe.to_string_lossy())
        );
        std::fs::write(&router_path, content)?;
        let _ = std::process::Command::new("update-desktop-database")
            .arg(&app_dir)
            .status();
        let _ = std::process::Command::new("xdg-mime")
            .args(["default", router_desktop_name(), "x-scheme-handler/https"])
            .status();
        let _ = std::process::Command::new("xdg-mime")
            .args(["default", router_desktop_name(), "x-scheme-handler/http"])
            .status();
        ensure!(
            is_linux_web_link_interception_enabled(),
            "the system kept its previous default browser"
        );
    } else {
        let fallback = get_fallback_browser_desktop();
        let _ = std::process::Command::new("xdg-mime")
            .args(["default", &fallback, "x-scheme-handler/https"])
            .status();
        let _ = std::process::Command::new("xdg-mime")
            .args(["default", &fallback, "x-scheme-handler/http"])
            .status();
        let _ = std::fs::remove_file(&router_path);
        let _ = std::process::Command::new("update-desktop-database")
            .arg(&app_dir)
            .status();
    }
    Ok(())
}

/// Sends a URL directly to the running GTK4 `org.cloudpulse.SoundCloud` instance via D-Bus
/// `org.freedesktop.Application.Open` (which triggers `connect_open` in `main.rs`).
#[cfg(target_os = "linux")]
pub fn forward_url_to_running_app(url: &str) -> bool {
    let escaped = url.replace('\\', "\\\\").replace('\'', "\\'");
    let uris_arg = format!("['{}']", escaped);
    std::process::Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.cloudpulse.SoundCloud",
            "--object-path",
            "/org/cloudpulse/SoundCloud",
            "--method",
            "org.freedesktop.Application.Open",
            &uris_arg,
            "{}",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Fast-path CLI router invoked by `soundcloud --handle-url <url>`.
/// Returns `true` if handled (process should exit immediately), or `false` to continue normal GTK launch.
#[cfg(target_os = "linux")]
pub fn handle_linux_router_cli(url: &str) -> bool {
    if is_soundcloud_url(url) && is_app_running_in_background() && forward_url_to_running_app(url) {
        return true;
    }

    // Forward to the user's real default browser immediately
    let fallback = get_fallback_browser_desktop();
    let _ = std::process::Command::new("gtk-launch")
        .args([&fallback, url])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    true
}

#[cfg(target_os = "windows")]
const WIN_URL_IPC_PIPE: &str = r"\\.\pipe\cloudpulse_soundcloud_url_ipc";

/// Sent instead of a URL when the app is started again: the running copy shows its window.
#[cfg(target_os = "windows")]
pub const SHOW_WINDOW: &str = "show-window";

/// Attempts to forward a SoundCloud URL, or `SHOW_WINDOW`, to an already-running Windows instance.
/// Returns `true` if the running instance accepted it.
#[cfg(target_os = "windows")]
pub fn try_forward_windows_url(url: &str) -> bool {
    use std::fs::OpenOptions;
    use std::io::Write;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

    if let Ok(mut pipe) = OpenOptions::new().write(true).open(WIN_URL_IPC_PIPE) {
        // Windows lets only the program just started come to the front, unless it passes that on
        // SAFETY: takes a plain number
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        if writeln!(pipe, "{}", url.trim()).is_ok() {
            let _ = pipe.flush();
            return true;
        }
    }
    false
}

/// Starts a background Win32 named-pipe listener that forwards incoming SoundCloud URLs
/// from secondary launches directly into the running Windows app.
#[cfg(target_os = "windows")]
pub fn start_windows_url_ipc_server<F>(on_url: F)
where
    F: Fn(String) + Send + Sync + 'static,
{
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const PIPE_ACCESS_INBOUND: u32 = 0x0000_0001;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const PIPE_UNLIMITED_INSTANCES: u32 = 255;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateNamedPipeW(
            lp_name: *const u16,
            dw_open_mode: u32,
            dw_pipe_mode: u32,
            n_max_instances: u32,
            n_out_buffer_size: u32,
            n_in_buffer_size: u32,
            n_default_time_out: u32,
            lp_security_attributes: *const c_void,
        ) -> Handle;
        fn ConnectNamedPipe(h_named_pipe: Handle, lp_overlapped: *mut c_void) -> i32;
        fn ReadFile(
            h_file: Handle,
            lp_buffer: *mut u8,
            n_number_of_bytes_to_read: u32,
            lp_number_of_bytes_read: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn DisconnectNamedPipe(h_named_pipe: Handle) -> i32;
        fn CloseHandle(h_object: Handle) -> i32;
        fn GetLastError() -> u32;
    }

    const ERROR_PIPE_CONNECTED: u32 = 535;

    std::thread::spawn(move || {
        let wide: Vec<u16> = std::ffi::OsStr::new(WIN_URL_IPC_PIPE)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        loop {
            let pipe = unsafe {
                CreateNamedPipeW(
                    wide.as_ptr(),
                    PIPE_ACCESS_INBOUND,
                    PIPE_TYPE_BYTE | PIPE_WAIT,
                    PIPE_UNLIMITED_INSTANCES,
                    0,
                    4096,
                    0,
                    null(),
                )
            };
            if pipe == INVALID_HANDLE_VALUE {
                std::thread::sleep(std::time::Duration::from_millis(500));
                continue;
            }
            let connected = unsafe {
                ConnectNamedPipe(pipe, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
            };
            if connected {
                let mut buf = [0u8; 4096];
                let mut read_len: u32 = 0;
                let ok = unsafe {
                    ReadFile(
                        pipe,
                        buf.as_mut_ptr(),
                        buf.len() as u32,
                        &mut read_len,
                        null_mut(),
                    )
                };
                if ok != 0 && read_len > 0 {
                    let text = String::from_utf8_lossy(&buf[..read_len as usize]);
                    for line in text.lines() {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            on_url(trimmed.to_string());
                        }
                    }
                }
                unsafe {
                    DisconnectNamedPipe(pipe);
                }
            }
            unsafe {
                CloseHandle(pipe);
            }
        }
    });
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn router_path_survives_an_update_while_running() {
        assert_eq!(strip_deleted_suffix("/bin/app (deleted)"), "/bin/app");
        assert_eq!(strip_deleted_suffix("/bin/app"), "/bin/app");
    }
}
