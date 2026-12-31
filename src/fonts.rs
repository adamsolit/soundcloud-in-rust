//! The app's own fonts: Adwaita Sans for Latin text and Noto Sans Arabic for Arabic.
//!
//! They are part of the binary, so text looks the same whatever the system has installed and however
//! the app was packaged. Both are under the SIL Open Font License (`assets/fonts/OFL.txt`).

use std::path::{Path, PathBuf};
use tracing::{info, warn};

/// For text drawn by hand. Keep in step with `font-family` in `ui/theme.css`.
pub const FAMILIES: &str = "Adwaita Sans, Noto Sans Arabic, sans-serif";

const FILES: [(&str, &[u8]); 5] = [
    (
        "AdwaitaSans-Regular.ttf",
        include_bytes!("../assets/fonts/AdwaitaSans-Regular.ttf"),
    ),
    (
        "NotoSansArabic-Regular.ttf",
        include_bytes!("../assets/fonts/NotoSansArabic-Regular.ttf"),
    ),
    (
        "NotoSansArabic-Medium.ttf",
        include_bytes!("../assets/fonts/NotoSansArabic-Medium.ttf"),
    ),
    (
        "NotoSansArabic-Bold.ttf",
        include_bytes!("../assets/fonts/NotoSansArabic-Bold.ttf"),
    ),
    ("OFL.txt", include_bytes!("../assets/fonts/OFL.txt")),
];

/// Makes the fonts available to this process only. Must run before GTK starts.
pub fn load() {
    let dir = crate::paths::data_dir().join("fonts");
    match unpack(&dir) {
        Ok(fonts) => register(&dir, &fonts),
        Err(e) => warn!("Could not unpack the app's fonts, using the system's: {e}"),
    }
}

/// Font libraries read from files, so the fonts are written out once and again when they change.
fn unpack(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut fonts = Vec::new();
    for (name, bytes) in FILES {
        let path = dir.join(name);
        if std::fs::read(&path).ok().as_deref() != Some(bytes) {
            // Renamed into place so another running copy never sees half a font
            let partial = dir.join(format!("{name}.{}.part", std::process::id()));
            std::fs::write(&partial, bytes)?;
            std::fs::rename(&partial, &path)?;
        }
        if name.ends_with(".ttf") {
            fonts.push(path);
        }
    }
    Ok(fonts)
}

#[cfg(not(target_os = "windows"))]
fn register(_dir: &Path, fonts: &[PathBuf]) {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::os::unix::ffi::OsStrExt;

    #[link(name = "fontconfig")]
    unsafe extern "C" {
        fn FcConfigAppFontAddFile(config: *mut c_void, file: *const c_char) -> c_int;
    }

    for font in fonts {
        let Ok(path) = CString::new(font.as_os_str().as_bytes()) else {
            continue;
        };
        // SAFETY: a null config means the current one, and `path` outlives the call
        if unsafe { FcConfigAppFontAddFile(std::ptr::null_mut(), path.as_ptr()) } == 0 {
            warn!("Could not load the font {font:?}");
        }
    }
    info!("Loaded the app's fonts");
}

/// Pango draws through Fontconfig here, as it does on Linux, so that text is shaped the same way.
#[cfg(target_os = "windows")]
fn register(dir: &Path, _fonts: &[PathBuf]) {
    let config_dir = crate::paths::data_dir().join("fontconfig");
    let written = std::fs::create_dir_all(&config_dir)
        .and_then(|()| std::fs::write(config_dir.join("fonts.conf"), fontconfig_file(dir)));
    if let Err(e) = written {
        warn!("Could not set up the app's fonts, using the system's: {e}");
        return;
    }
    set_c_env("FONTCONFIG_PATH", config_dir.as_os_str());
    set_c_env("PANGOCAIRO_BACKEND", "fc".as_ref());
    info!("Loaded the app's fonts");
}

/// Sets a variable where C libraries look for it. Their `getenv` reads a copy made when the process
/// started, which `std::env::set_var` does not change.
#[cfg(target_os = "windows")]
fn set_c_env(name: &str, value: &std::ffi::OsStr) {
    use std::ffi::{OsStr, c_char, c_void};
    use std::os::windows::ffi::OsStrExt;

    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    type PutEnv = unsafe extern "C" fn(*const u16, *const u16) -> i32;
    let wide = |s: &OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();

    // SAFETY: called before other threads start, and every string is null-terminated
    unsafe {
        std::env::set_var(name, value);
        // GTK's libraries use the Universal C Runtime, which may not be the one Rust links to
        let module = LoadLibraryW(wide("ucrtbase.dll".as_ref()).as_ptr());
        if module.is_null() {
            return;
        }
        let put_env = GetProcAddress(module, c"_wputenv_s".as_ptr());
        if !put_env.is_null() {
            let put_env = std::mem::transmute::<*mut c_void, PutEnv>(put_env);
            put_env(wide(name.as_ref()).as_ptr(), wide(value).as_ptr());
        }
    }
}

/// The system's fonts stay available for other scripts and emoji.
#[cfg(any(target_os = "windows", test))]
fn fontconfig_file(fonts_dir: &Path) -> String {
    let fonts_dir = fonts_dir
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <dir>{fonts_dir}</dir>
  <dir>WINDOWSFONTDIR</dir>
  <cachedir>LOCAL_APPDATA_FONTCONFIG_CACHE</cachedir>
  <alias>
    <family>sans-serif</family>
    <prefer>
      <family>Adwaita Sans</family>
      <family>Noto Sans Arabic</family>
      <family>Segoe UI</family>
      <family>Segoe UI Emoji</family>
    </prefer>
  </alias>
</fontconfig>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_and_repairs_the_fonts() {
        let dir = std::env::temp_dir().join(format!("cloudpulse-fonts-{}", std::process::id()));
        let fonts = unpack(&dir).unwrap();
        assert_eq!(fonts.len(), 4);
        std::fs::write(&fonts[0], b"damaged").unwrap();
        unpack(&dir).unwrap();
        assert_eq!(std::fs::read(&fonts[0]).unwrap(), FILES[0].1);
        // Nothing half-written is left behind
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), FILES.len());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stylesheet_asks_for_the_bundled_fonts_first() {
        let wanted = "font-family: 'Adwaita Sans', 'Noto Sans Arabic', sans-serif;";
        assert!(crate::ui::theme::CSS.contains(wanted));
        assert_eq!(FAMILIES, "Adwaita Sans, Noto Sans Arabic, sans-serif");
    }

    #[test]
    fn windows_config_escapes_the_folder_name() {
        let conf = fontconfig_file(Path::new(r"C:\Users\A & B\fonts"));
        assert!(conf.contains(r"<dir>C:\Users\A &amp; B\fonts</dir>"));
    }
}
