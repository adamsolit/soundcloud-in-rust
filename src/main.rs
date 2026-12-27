#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use cloudpulse::app;
use cloudpulse::ui;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use tracing::{error, info};

const APP_ID: &str = "org.cloudpulse.SoundCloud";

/// `--enable-link-router` / `--disable-link-router`: same as the toggle in Settings.
#[cfg(target_os = "linux")]
fn set_link_router(enabled: bool) {
    use cloudpulse::url_handler;
    if let Err(e) = url_handler::set_linux_web_link_interception(enabled) {
        eprintln!("Could not update the link handler: {e:#}");
        return;
    }
    if let Ok(db) = cloudpulse::db::storage::Database::new() {
        let _ = db.set_bool_setting(url_handler::LINK_SETTING, enabled);
    }
}

fn main() {
    // Fast-path Linux URL router (`soundcloud --handle-url <url>`) before initializing GTK/Tokio
    #[cfg(target_os = "linux")]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.len() >= 3 && args[1] == "--handle-url" {
            if cloudpulse::url_handler::handle_linux_router_cli(&args[2]) {
                return;
            }
        } else if args.len() >= 2 && args[1] == "--enable-link-router" {
            set_link_router(true);
            return;
        } else if args.len() >= 2 && args[1] == "--disable-link-router" {
            set_link_router(false);
            return;
        }
    }

    // Fast-path Windows single-instance URL forwarding when launched with a SoundCloud URL
    #[cfg(target_os = "windows")]
    let initial_windows_url: Option<String> = {
        let maybe_url = std::env::args()
            .skip(1)
            .find(|a| cloudpulse::url_handler::is_soundcloud_url(a));
        if let Some(ref u) = maybe_url {
            if cloudpulse::url_handler::try_forward_windows_url(u) {
                return;
            }
        }
        maybe_url
    };

    // Initialize structured logging (also tee to cloudpulse.log on Windows where GUI subsystem hides stdout)
    #[cfg(target_os = "windows")]
    {
        let log_dir = cloudpulse::paths::data_dir();
        let _ = std::fs::create_dir_all(&log_dir);
        let log_path = log_dir.join("cloudpulse.log");
        // After a crash the interesting log is the previous one
        let _ = std::fs::rename(&log_path, log_dir.join("cloudpulse.previous.log"));
        let log_file = std::fs::File::create(&log_path)
            .ok()
            .map(std::sync::Mutex::new);
        let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,cloudpulse=debug"));

        if let Some(file_mutex) = log_file {
            use std::io::Write;
            struct TeeWriter(std::sync::Arc<std::sync::Mutex<std::fs::File>>);
            impl Write for TeeWriter {
                fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                    let _ = std::io::stderr().write_all(buf);
                    if let Ok(mut f) = self.0.lock() {
                        let _ = f.write_all(buf);
                    }
                    Ok(buf.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    let _ = std::io::stderr().flush();
                    if let Ok(mut f) = self.0.lock() {
                        let _ = f.flush();
                    }
                    Ok(())
                }
            }
            let file_arc = std::sync::Arc::new(file_mutex);
            tracing_subscriber::fmt()
                .with_env_filter(env_filter)
                .with_ansi(false)
                .with_writer(move || TeeWriter(std::sync::Arc::clone(&file_arc)))
                .init();
        } else {
            tracing_subscriber::fmt().with_env_filter(env_filter).init();
        }
    }
    #[cfg(not(target_os = "windows"))]
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,cloudpulse=debug")),
        )
        .init();

    cloudpulse::crash::begin();
    #[cfg(target_os = "windows")]
    cloudpulse::crash::log_gtk_messages();

    // Windows startup environment setup
    #[cfg(target_os = "windows")]
    {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                // Ensure PATH contains the application folder so mpv.exe and all DLLs are resolved
                if let Some(path) = std::env::var_os("PATH") {
                    let mut paths = std::env::split_paths(&path).collect::<Vec<_>>();
                    paths.insert(0, dir.to_path_buf());
                    if let Ok(new_path) = std::env::join_paths(paths) {
                        unsafe {
                            std::env::set_var("PATH", new_path);
                        }
                    }
                }

                // GSettings Schemas
                let schema_dir = dir.join("share").join("glib-2.0").join("schemas");
                if schema_dir.exists() && std::env::var_os("GSETTINGS_SCHEMA_DIR").is_none() {
                    unsafe {
                        std::env::set_var("GSETTINGS_SCHEMA_DIR", &schema_dir);
                    }
                }

                // GDK Pixbuf loaders cache
                let loader_cache = dir
                    .join("lib")
                    .join("gdk-pixbuf-2.0")
                    .join("2.10.0")
                    .join("loaders.cache");
                if loader_cache.exists() && std::env::var_os("GDK_PIXBUF_MODULE_FILE").is_none() {
                    unsafe {
                        std::env::set_var("GDK_PIXBUF_MODULE_FILE", &loader_cache);
                    }
                }

                // TLS CA certificate bundle for bundled curl/ffmpeg/mpv HTTPS streams
                let ca_bundle = dir
                    .join("etc")
                    .join("ssl")
                    .join("certs")
                    .join("ca-bundle.crt");
                if ca_bundle.exists() {
                    if std::env::var_os("SSL_CERT_FILE").is_none() {
                        unsafe {
                            std::env::set_var("SSL_CERT_FILE", &ca_bundle);
                        }
                    }
                    if std::env::var_os("CURL_CA_BUNDLE").is_none() {
                        unsafe {
                            std::env::set_var("CURL_CA_BUNDLE", &ca_bundle);
                        }
                    }
                }

                // Register bundled fonts and configure Fontconfig for Linux-identical text & Arabic shaping
                let fonts_dir = dir.join("share").join("fonts");
                if fonts_dir.exists() {
                    load_bundled_fonts(&fonts_dir);
                    configure_windows_fontconfig(dir, &fonts_dir);
                }
            }
        }
    }

    // Create and enter Tokio multi-threaded runtime context
    let tokio_rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(8)
        .thread_stack_size(2 * 1024 * 1024)
        .enable_all()
        .build()
        .expect("Failed to build Tokio runtime");
    let _tokio_guard = tokio_rt.enter();

    info!("Starting SoundCloud Desktop Client...");

    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gtk4::gio::ApplicationFlags::HANDLES_OPEN)
        .build();

    let app_holder: Rc<RefCell<Option<app::Application>>> = Rc::new(RefCell::new(None));

    app.connect_startup(|_| {
        info!("GTK connect_startup called");
        ensure_desktop_integration();
        ui::load_css();
    });

    #[cfg(target_os = "windows")]
    fn start_win_ipc(holder: Rc<RefCell<Option<app::Application>>>) {
        let (url_tx, mut url_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        cloudpulse::url_handler::start_windows_url_ipc_server(move |u| {
            let _ = url_tx.send(u);
        });
        glib::spawn_future_local(async move {
            while let Some(u) = url_rx.recv().await {
                if let Some(ref app_ref) = *holder.borrow() {
                    app_ref.window.window().present();
                    app_ref.open_soundcloud_url(&u);
                }
            }
        });
    }

    let app_holder_activate = Rc::clone(&app_holder);
    #[cfg(target_os = "windows")]
    let win_initial_url_cell = Rc::new(RefCell::new(initial_windows_url));
    #[cfg(target_os = "windows")]
    let win_initial_url_act = Rc::clone(&win_initial_url_cell);
    app.connect_activate(move |adw_app| {
        info!("GTK connect_activate called");
        if app_holder_activate.borrow().is_none() {
            match app::Application::new(adw_app) {
                Ok(application) => {
                    info!("Presenting main application window");
                    application.window.window().present();
                    #[cfg(target_os = "windows")]
                    {
                        if let Some(url) = win_initial_url_act.borrow_mut().take() {
                            application.open_soundcloud_url(&url);
                        }
                        start_win_ipc(Rc::clone(&app_holder_activate));
                    }
                    *app_holder_activate.borrow_mut() = Some(application);
                }
                Err(e) => {
                    error!("Fatal application initialization error: {}", e);
                }
            }
        } else if let Some(ref application) = *app_holder_activate.borrow() {
            application.window.window().present();
        }
    });

    let app_holder_open = Rc::clone(&app_holder);
    #[cfg(target_os = "windows")]
    let win_initial_url_open = Rc::clone(&win_initial_url_cell);
    app.connect_open(move |adw_app, files, _hint| {
        info!("GTK connect_open called with {} URI(s)", files.len());
        if app_holder_open.borrow().is_none() {
            match app::Application::new(adw_app) {
                Ok(application) => {
                    application.window.window().present();
                    #[cfg(target_os = "windows")]
                    {
                        win_initial_url_open.borrow_mut().take();
                        start_win_ipc(Rc::clone(&app_holder_open));
                    }
                    *app_holder_open.borrow_mut() = Some(application);
                }
                Err(e) => {
                    error!("Fatal application initialization error: {}", e);
                    return;
                }
            }
        }
        if let Some(ref application) = *app_holder_open.borrow() {
            application.window.window().present();
            for file in files {
                let uri = file.uri().to_string();
                application.open_soundcloud_url(&uri);
            }
        }
    });

    info!("Calling app.run()...");
    let exit_status = app.run();
    cloudpulse::crash::end();
    info!("app.run() finished with status: {:?}", exit_status);
}

#[cfg(target_os = "windows")]
fn load_bundled_fonts(fonts_dir: &std::path::Path) {
    use std::os::windows::ffi::OsStrExt;
    unsafe extern "system" {
        fn AddFontResourceExW(lpszFilename: *const u16, fl: u32, pdv: *mut std::ffi::c_void)
        -> i32;
    }
    const FR_PRIVATE: u32 = 0x10;

    if let Ok(entries) = std::fs::read_dir(fonts_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("ttf")
                || ext.eq_ignore_ascii_case("otf")
                || ext.eq_ignore_ascii_case("ttc")
            {
                let wide: Vec<u16> = path
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                unsafe {
                    let ret = AddFontResourceExW(wide.as_ptr(), FR_PRIVATE, std::ptr::null_mut());
                    if ret > 0 {
                        info!(
                            "Loaded bundled font: {:?}",
                            path.file_name().unwrap_or_default()
                        );
                    }
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn configure_windows_fontconfig(exe_dir: &std::path::Path, fonts_dir: &std::path::Path) {
    let etc_fonts_dir = exe_dir.join("etc").join("fonts");
    if !etc_fonts_dir.exists() {
        return;
    }

    let fc_dir = cloudpulse::paths::data_dir().join("fontconfig");
    if std::fs::create_dir_all(&fc_dir).is_err() {
        return;
    }

    let escape_xml = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };

    let mut conf = String::from(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<fontconfig>\n",
    );
    conf.push_str(&format!(
        "  <dir>{}</dir>\n",
        escape_xml(&fonts_dir.to_string_lossy())
    ));

    let main_conf = etc_fonts_dir.join("fonts.conf");
    if main_conf.exists() {
        conf.push_str(&format!(
            "  <include ignore_missing=\"yes\">{}</include>\n",
            escape_xml(&main_conf.to_string_lossy())
        ));
    }
    let conf_d = etc_fonts_dir.join("conf.d");
    if conf_d.exists() {
        conf.push_str(&format!(
            "  <include ignore_missing=\"yes\">{}</include>\n",
            escape_xml(&conf_d.to_string_lossy())
        ));
    }
    conf.push_str("</fontconfig>\n");

    if std::fs::write(fc_dir.join("fonts.conf"), conf).is_ok() {
        unsafe {
            if std::env::var_os("FONTCONFIG_PATH").is_none() {
                std::env::set_var("FONTCONFIG_PATH", &fc_dir);
            }
            if std::env::var_os("PANGOCAIRO_BACKEND").is_none() {
                std::env::set_var("PANGOCAIRO_BACKEND", "fc");
            }
        }
        info!("Configured Fontconfig PangoCairo backend at {:?}", fc_dir);
    }
}

#[cfg(target_os = "windows")]
fn ensure_desktop_integration() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let icon_dir = dir.join("share").join("icons");
            if icon_dir.exists() {
                if let Some(display) = gdk4::Display::default() {
                    let theme = gtk4::IconTheme::for_display(&display);
                    theme.add_search_path(&icon_dir);
                    theme.add_search_path(&icon_dir.join("hicolor"));
                    theme.add_search_path(&icon_dir.join("Adwaita"));
                }
            }
        }
        register_windows_url_protocol(&exe);
    }
}

#[cfg(target_os = "windows")]
fn register_windows_url_protocol(exe: &std::path::Path) {
    use std::ffi::c_void;
    type Hkey = isize;
    const HKEY_CURRENT_USER: Hkey = -2147483647isize;
    const KEY_WRITE: u32 = 0x20006;
    const REG_SZ: u32 = 1;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegCreateKeyExW(
            h_key: Hkey,
            lp_sub_key: *const u16,
            reserved: u32,
            lp_class: *const u16,
            dw_options: u32,
            sam_desired: u32,
            lp_security_attributes: *const c_void,
            phk_result: *mut Hkey,
            lpdw_disposition: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            h_key: Hkey,
            lp_value_name: *const u16,
            reserved: u32,
            dw_type: u32,
            lp_data: *const u8,
            cb_data: u32,
        ) -> i32;
        fn RegCloseKey(h_key: Hkey) -> i32;
    }

    let set_reg_sz = |subkey: &str, name: Option<&str>, value: &str| {
        let sk_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
        let val_w: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let name_w: Option<Vec<u16>> =
            name.map(|n| n.encode_utf16().chain(std::iter::once(0)).collect());
        let mut hkey: Hkey = 0;
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sk_w.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if rc == 0 {
            let name_ptr = name_w
                .as_ref()
                .map(|v| v.as_ptr())
                .unwrap_or(std::ptr::null());
            let bytes = (val_w.len() * 2) as u32;
            unsafe {
                RegSetValueExW(
                    hkey,
                    name_ptr,
                    0,
                    REG_SZ,
                    val_w.as_ptr() as *const u8,
                    bytes,
                );
                RegCloseKey(hkey);
            }
        }
    };

    let exe_str = exe.to_string_lossy();
    set_reg_sz(
        r"Software\Classes\soundcloud",
        None,
        "URL:SoundCloud Protocol",
    );
    set_reg_sz(r"Software\Classes\soundcloud", Some("URL Protocol"), "");
    set_reg_sz(
        r"Software\Classes\soundcloud\DefaultIcon",
        None,
        &format!("\"{}\",0", exe_str),
    );
    set_reg_sz(
        r"Software\Classes\soundcloud\shell\open\command",
        None,
        &format!("\"{}\" \"%1\"", exe_str),
    );
}

#[cfg(target_os = "linux")]
fn ensure_desktop_integration() {
    let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else {
        return;
    };
    let app_dir = home.join(".local/share/applications");
    let icon_dir = home.join(".local/share/icons/hicolor/scalable/apps");
    let desktop_id_file = app_dir.join(format!("{}.desktop", APP_ID));
    let desktop_alias_file = app_dir.join("soundcloud.desktop");
    let icon_id_file = icon_dir.join(format!("{}.svg", APP_ID));
    let icon_alias_file = icon_dir.join("soundcloud.svg");

    let _ = std::fs::create_dir_all(&icon_dir);
    let icon_bytes = include_bytes!("../assets/soundcloud_app_icon.svg");
    if !icon_id_file.exists() {
        let _ = std::fs::write(&icon_id_file, icon_bytes);
    }
    if !icon_alias_file.exists() {
        let _ = std::fs::write(&icon_alias_file, icon_bytes);
    }

    if let Some(display) = gdk4::Display::default() {
        let theme = gtk4::IconTheme::for_display(&display);
        theme.add_search_path(&icon_dir);
    }

    let _ = std::fs::create_dir_all(&app_dir);
    let current_exe =
        std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("soundcloud"));
    let exe_str = current_exe.to_string_lossy();

    let desktop_content = format!(
        "[Desktop Entry]\n\
         Name=SoundCloud\n\
         Comment=Native SoundCloud client for Linux & Wayland\n\
         Exec=\"{}\" %u\n\
         Icon={}\n\
         Terminal=false\n\
         Type=Application\n\
         Categories=AudioVideo;Audio;Player;\n\
         MimeType=x-scheme-handler/soundcloud;\n\
         Keywords=SoundCloud;Streaming;Audio;Waveform;Player;\n\
         StartupNotify=true\n\
         StartupWMClass={}\n",
        exe_str, APP_ID, APP_ID
    );

    let up_to_date = |path: &std::path::Path| {
        std::fs::read_to_string(path).is_ok_and(|current| current == desktop_content)
    };
    if up_to_date(&desktop_id_file) && up_to_date(&desktop_alias_file) {
        return;
    }
    let _ = std::fs::write(&desktop_id_file, &desktop_content);
    let _ = std::fs::write(&desktop_alias_file, &desktop_content);
    // These can take a while; the window shouldn't wait for them
    std::thread::spawn(move || {
        let _ = std::process::Command::new("update-desktop-database")
            .arg(&app_dir)
            .status();
        let _ = std::process::Command::new("xdg-mime")
            .args([
                "default",
                &format!("{}.desktop", APP_ID),
                "x-scheme-handler/soundcloud",
            ])
            .status();
    });
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn ensure_desktop_integration() {}
