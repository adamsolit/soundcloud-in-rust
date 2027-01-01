//! Crash reports, and recovery from graphics-driver crashes on Windows.
//!
//! A release build has no console, so without this a crash leaves nothing to look at. Reports go to
//! `crash.log` in the data directory; the next launch offers to show them.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Reports beyond this size are dropped, oldest first, so a crash loop can't fill the disk.
const MAX_REPORT_BYTES: u64 = 256 * 1024;
/// Starts in a row that died early without a report (the driver can end the process on the spot)
/// before switching to safe graphics.
const UNCLEAN_LIMIT: u32 = 2;
/// Crashes in native code, in one version, before switching to safe graphics.
const NATIVE_LIMIT: u32 = 2;
/// A run that got this far started fine. However it ends, graphics were not the problem: Windows
/// shutting down or the task manager look just like a driver ending the app.
pub const SETTLED_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn report_path() -> PathBuf {
    crate::paths::data_dir().join("crash.log")
}

/// Exists between a crash and the next launch. Contains "native" for crashes outside Rust code.
fn marker_path() -> PathBuf {
    crate::paths::data_dir().join("crash_pending")
}

/// What the previous run left behind.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LastRun {
    /// A report was written and the app did not shut down normally afterwards.
    pub crashed: bool,
    /// The crash happened in a library or driver.
    pub native: bool,
    /// Runs in a row that ended without shutting down.
    pub unclean_streak: u32,
}

/// Decides whether to draw without the graphics card, from the last run and what is remembered about
/// earlier ones. Also returns what to remember from now on.
///
/// Safe graphics are a last resort: pages full of covers then scroll at a fraction of the speed.
#[cfg(any(target_os = "windows", test))]
fn judge_graphics(last: LastRun, remembered: Option<&str>) -> (bool, Option<String>) {
    // "2.0.0 1": crashes counted for one version, so an update starts over
    let before = remembered
        .and_then(|text| text.trim().split_once(' '))
        .filter(|(version, _)| *version == VERSION)
        .and_then(|(_, count)| count.parse().ok())
        .unwrap_or(0);
    let mut count: u32 = before;
    if last.native {
        count = count.saturating_add(1);
    }
    if last.unclean_streak >= UNCLEAN_LIMIT {
        count = count.max(NATIVE_LIMIT);
    }
    let remember = (count != before).then(|| format!("{VERSION} {count}"));
    (count >= NATIVE_LIMIT, remember)
}

/// Held for the life of the process, so a second instance is not mistaken for a crash.
static SESSION: OnceLock<File> = OnceLock::new();
static LAST_RUN: OnceLock<LastRun> = OnceLock::new();

/// Remembers crashes that may be the graphics driver's fault.
fn graphics_path() -> PathBuf {
    crate::paths::data_dir().join("safe_graphics")
}

static CHOSE_GRAPHICS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether `GSK_RENDERER` and `GDK_DEBUG` were set by the app itself, not by the user.
pub fn chose_graphics() -> bool {
    CHOSE_GRAPHICS.load(std::sync::atomic::Ordering::Relaxed)
}

static SAFE_GRAPHICS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this run draws without the graphics card because of earlier crashes.
pub fn uses_safe_graphics() -> bool {
    SAFE_GRAPHICS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Uses the graphics card again from the next launch on.
pub fn leave_safe_graphics() {
    let _ = std::fs::remove_file(graphics_path());
}

pub fn last_run() -> LastRun {
    LAST_RUN.get().copied().unwrap_or_default()
}

/// Installs the crash handlers and records that a run started. Call once, before GTK starts.
pub fn begin() {
    trim_report(&report_path());
    install_panic_hook();
    #[cfg(target_os = "windows")]
    native::install(&report_path(), &marker_path());

    let dir = crate::paths::data_dir();
    if let Some((file, last)) = begin_session(&dir.join("session.lock"), &marker_path()) {
        let _ = SESSION.set(file);
        let _ = LAST_RUN.set(last);
        #[cfg(target_os = "windows")]
        choose_graphics(last, &graphics_path());
    }
}

/// Marks this run as properly shut down.
pub fn end() {
    if let Some(mut file) = SESSION.get() {
        let _ = file.set_len(0);
        let _ = file.flush();
        // A background error the app survived is not a crash
        let _ = std::fs::remove_file(marker_path());
    }
}

/// Call once the app has run for `SETTLED_AFTER`.
pub fn settled() {
    if let Some(file) = SESSION.get() {
        let _ = file.set_len(0);
    }
}

/// Returns `None` when another instance is running. The file holds the number of runs in a row,
/// including this one, that have neither settled nor shut down (yet).
fn begin_session(lock: &Path, marker: &Path) -> Option<(File, LastRun)> {
    let mut file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)
        .ok()?;
    file.try_lock().ok()?;

    let mut text = String::new();
    let _ = file.read_to_string(&mut text);
    let unclean_streak = text.trim().parse().unwrap_or(0);
    let marker_text = std::fs::read_to_string(marker).ok();
    let _ = std::fs::remove_file(marker);

    let _ = file.set_len(0);
    let _ = file.seek(SeekFrom::Start(0));
    let _ = write!(file, "{}", unclean_streak + 1);
    let last = LastRun {
        crashed: marker_text.is_some(),
        native: marker_text.is_some_and(|t| t.starts_with("native")),
        unclean_streak,
    };
    Some((file, last))
}

/// Setting: draw with the graphics card on Windows. Off at first, as in GTK 4.24 itself: with some
/// cards windows get black borders. Elsewhere GTK's own choice is fine.
pub const GRAPHICS_CARD_SETTING: &str = "use_graphics_card";

/// The processor draws unless the user chose the graphics card and the app doesn't keep crashing
/// with it. An explicit `GSK_RENDERER` always wins.
#[cfg(target_os = "windows")]
fn choose_graphics(last: LastRun, remembered: &Path) {
    if std::env::var_os("GSK_RENDERER").is_some() {
        return;
    }
    CHOSE_GRAPHICS.store(true, std::sync::atomic::Ordering::Relaxed);
    let wanted = crate::db::storage::Database::new()
        .is_ok_and(|db| db.get_bool_setting(GRAPHICS_CARD_SETTING, false));
    // SAFETY, here and below: called from `main` before any other thread exists
    let use_processor = || unsafe { std::env::set_var("GSK_RENDERER", "cairo") };
    if !wanted {
        return use_processor();
    }
    let text = std::fs::read_to_string(remembered).ok();
    let (safe, remember) = judge_graphics(last, text.as_deref());
    if let Some(remember) = remember {
        let _ = std::fs::write(remembered, remember);
    }
    if safe {
        tracing::warn!("Using safe graphics after repeated crashes ({:?})", last);
        SAFE_GRAPHICS.store(true, std::sync::atomic::Ordering::Relaxed);
        return use_processor();
    }
    // GTK draws with the graphics card only through DirectComposition, and since 4.24 that has to
    // be asked for. Naming the renderer makes GTK log the reason if it can't be used.
    let debug = match std::env::var("GDK_DEBUG") {
        Ok(flags) if !flags.is_empty() => format!("{flags},dcomp"),
        _ => "dcomp".to_string(),
    };
    unsafe {
        std::env::set_var("GDK_DEBUG", debug);
        std::env::set_var("GSK_RENDERER", "gl");
    }
}

fn trim_report(path: &Path) {
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    if bytes.len() as u64 > MAX_REPORT_BYTES {
        let keep = &bytes[bytes.len() - MAX_REPORT_BYTES as usize / 2..];
        let _ = crate::paths::write_atomic(path, keep, false);
    }
}

fn append_report(kind: &str, details: &str) {
    let text = format!(
        "\n=== {} | SoundCloud {} on {} | {} ===\n{}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        VERSION,
        std::env::consts::OS,
        kind,
        details
    );
    if let Ok(mut file) = File::options()
        .create(true)
        .append(true)
        .open(report_path())
    {
        let _ = file.write_all(text.as_bytes());
    }
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        append_report(
            "internal error",
            &format!(
                "thread: {}\n{}\n{}",
                thread.name().unwrap_or("unnamed"),
                info,
                std::backtrace::Backtrace::force_capture()
            ),
        );
        let _ = std::fs::write(marker_path(), "panic");
        default_hook(info);
    }));
}

/// Copies GTK's own warnings into the log. They would otherwise go to a console that isn't there.
#[cfg(target_os = "windows")]
pub fn log_gtk_messages() {
    /// Some drivers cause a warning per frame; the first ones say it all.
    const MAX_MESSAGES: u32 = 300;
    static SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    glib::log_set_writer_func(|level, fields| {
        let field = |key: &str| {
            fields
                .iter()
                .find(|f| f.key() == key)
                .and_then(|f| f.value_str())
                .unwrap_or_default()
        };
        let (domain, message) = (field("GLIB_DOMAIN"), field("MESSAGE"));
        match level {
            glib::LogLevel::Error => {
                // GLib ends the process right after this
                tracing::error!("{domain}: {message}");
                append_report("fatal library error", &format!("{domain}: {message}"));
                let _ = std::fs::write(marker_path(), "native");
            }
            glib::LogLevel::Critical | glib::LogLevel::Warning
                if SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < MAX_MESSAGES =>
            {
                tracing::warn!("{domain}: {message}");
            }
            _ => {}
        }
        glib::LogWriterOutput::Handled
    });
}

/// Catches access violations and the like, which never reach the panic hook.
///
/// The handler runs in a broken process: it must not allocate, lock or panic.
#[cfg(target_os = "windows")]
mod native {
    use std::ffi::c_void;
    use std::fmt::Write;
    use std::path::Path;
    use std::ptr::{null, null_mut};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};

    type Handle = *mut c_void;
    const INVALID_HANDLE: Handle = -1isize as Handle;
    const FILE_APPEND_DATA: u32 = 0x4;
    const FILE_SHARE_ALL: u32 = 0x7;
    const CREATE_ALWAYS: u32 = 2;
    const OPEN_ALWAYS: u32 = 4;
    const MODULE_FROM_ADDRESS: u32 = 0x4 | 0x2; // ..._FROM_ADDRESS | ..._UNCHANGED_REFCOUNT
    const CONTINUE_SEARCH: i32 = 0;
    const MAX_FRAMES: usize = 48;

    #[repr(C)]
    struct ExceptionRecord {
        code: u32,
        flags: u32,
        nested: *mut ExceptionRecord,
        address: *mut c_void,
        parameter_count: u32,
        parameters: [usize; 15],
    }

    #[repr(C)]
    struct ExceptionPointers {
        record: *mut ExceptionRecord,
        context: *mut c_void,
    }

    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    type Filter = unsafe extern "system" fn(*const ExceptionPointers) -> i32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetUnhandledExceptionFilter(filter: Option<Filter>) -> Option<Filter>;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
        fn WriteFile(
            file: Handle,
            buffer: *const u8,
            length: u32,
            written: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetCurrentThreadId() -> u32;
        fn GetLocalTime(time: *mut SystemTime);
        fn GetModuleHandleExW(flags: u32, address: *const u16, module: *mut Handle) -> i32;
        fn GetModuleFileNameW(module: Handle, name: *mut u16, size: u32) -> u32;
        fn RtlCaptureStackBackTrace(
            skip: u32,
            count: u32,
            frames: *mut *mut c_void,
            hash: *mut u32,
        ) -> u16;
    }

    struct Paths {
        report: Vec<u16>,
        marker: Vec<u16>,
    }

    static PATHS: OnceLock<Paths> = OnceLock::new();
    static PREVIOUS: OnceLock<Option<Filter>> = OnceLock::new();
    static HANDLED: AtomicBool = AtomicBool::new(false);

    fn wide(path: &Path) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    pub fn install(report: &Path, marker: &Path) {
        let paths = Paths {
            report: wide(report),
            marker: wide(marker),
        };
        if PATHS.set(paths).is_ok() {
            // SAFETY: `handler` matches the required signature and lives for the whole program
            let _ = PREVIOUS.set(unsafe { SetUnhandledExceptionFilter(Some(handler)) });
        }
    }

    /// Text on the stack; whatever doesn't fit is cut off.
    struct Buffer {
        bytes: [u8; 8192],
        len: usize,
    }

    impl Write for Buffer {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            let room = self.bytes.len() - self.len;
            let take = s.len().min(room);
            self.bytes[self.len..self.len + take].copy_from_slice(&s.as_bytes()[..take]);
            self.len += take;
            Ok(())
        }
    }

    unsafe fn save(path: &[u16], disposition: u32, bytes: &[u8]) {
        unsafe {
            let file = CreateFileW(
                path.as_ptr(),
                FILE_APPEND_DATA,
                FILE_SHARE_ALL,
                null(),
                disposition,
                0x80, // FILE_ATTRIBUTE_NORMAL
                null_mut(),
            );
            if file != INVALID_HANDLE {
                let mut written = 0;
                WriteFile(
                    file,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                    &mut written,
                    null_mut(),
                );
                CloseHandle(file);
            }
        }
    }

    /// Writes "library.dll+0x1234", which can be looked up in that library later.
    unsafe fn write_location(out: &mut Buffer, address: *const c_void) {
        let mut module: Handle = null_mut();
        let mut name = [0u16; 512];
        let mut length = 0;
        unsafe {
            if GetModuleHandleExW(MODULE_FROM_ADDRESS, address.cast(), &mut module) != 0 {
                length = GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) as usize;
            }
        }
        let path = &name[..length.min(name.len())];
        // Only the file name: the folder can contain the user's name
        let start = path
            .iter()
            .rposition(|c| *c == u16::from(b'\\'))
            .map_or(0, |i| i + 1);
        for c in char::decode_utf16(path[start..].iter().copied()) {
            let _ = out.write_char(c.unwrap_or('?'));
        }
        if path.is_empty() {
            let _ = writeln!(out, "unknown 0x{:x}", address as usize);
        } else {
            let offset = (address as usize).wrapping_sub(module as usize);
            let _ = writeln!(out, "+0x{offset:x}");
        }
    }

    unsafe extern "system" fn handler(info: *const ExceptionPointers) -> i32 {
        // A second fault, in here or on another thread, must not start over
        if !HANDLED.swap(true, Ordering::SeqCst)
            && let Some(paths) = PATHS.get()
        {
            let mut out = Buffer {
                bytes: [0; 8192],
                len: 0,
            };
            let mut now = SystemTime::default();
            unsafe {
                GetLocalTime(&mut now);
                let _ = writeln!(
                    out,
                    "\n=== {:04}-{:02}-{:02} {:02}:{:02}:{:02} | SoundCloud {} on windows | crash ===",
                    now.year,
                    now.month,
                    now.day,
                    now.hour,
                    now.minute,
                    now.second,
                    super::VERSION
                );
                if let Some(record) = info.as_ref().and_then(|i| i.record.as_ref()) {
                    let _ = write!(
                        out,
                        "code: 0x{:08x}, thread: {}\nat: ",
                        record.code,
                        GetCurrentThreadId()
                    );
                    write_location(&mut out, record.address);
                }
                // The most important part is saved first, in case walking the stack fails
                save(&paths.marker, CREATE_ALWAYS, b"native");
                save(&paths.report, OPEN_ALWAYS, &out.bytes[..out.len]);

                out.len = 0;
                let mut frames = [null_mut(); MAX_FRAMES];
                let count =
                    RtlCaptureStackBackTrace(0, MAX_FRAMES as u32, frames.as_mut_ptr(), null_mut());
                let _ = writeln!(out, "called from:");
                for frame in &frames[..count as usize] {
                    let _ = out.write_str("  ");
                    write_location(&mut out, *frame);
                }
                save(&paths.report, OPEN_ALWAYS, &out.bytes[..out.len]);
            }
        }
        match PREVIOUS.get() {
            // SAFETY: the previous filter has the same contract as this one
            Some(Some(previous)) => unsafe { previous(info) },
            _ => CONTINUE_SEARCH,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cloudpulse_{name}_{:08x}", fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn counts_runs_that_never_shut_down() {
        let dir = temp_dir("session");
        let (lock, marker) = (dir.join("session.lock"), dir.join("crash_pending"));

        let (first, last) = begin_session(&lock, &marker).unwrap();
        assert_eq!(last, LastRun::default());
        // A second instance next to a running one is not a crash
        assert!(begin_session(&lock, &marker).is_none());
        drop(first); // Died without `end`

        let (second, last) = begin_session(&lock, &marker).unwrap();
        assert_eq!(last.unclean_streak, 1);
        assert!(!last.crashed);
        drop(second);

        std::fs::write(&marker, "native").unwrap();
        let (third, last) = begin_session(&lock, &marker).unwrap();
        assert_eq!(last.unclean_streak, 2);
        assert!(last.crashed && last.native);
        third.set_len(0).unwrap(); // What `end` does
        drop(third);

        let (_fourth, last) = begin_session(&lock, &marker).unwrap();
        assert_eq!(last, LastRun::default(), "each crash is reported once");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn safe_graphics_only_after_repeated_trouble() {
        let run = |native, unclean_streak| LastRun {
            crashed: native,
            native,
            unclean_streak,
        };
        let saved = |count| format!("{VERSION} {count}");
        assert_eq!(judge_graphics(run(false, 0), None), (false, None));
        assert_eq!(judge_graphics(run(false, 1), None), (false, None));
        // One crash can have any cause
        assert_eq!(judge_graphics(run(true, 1), None), (false, Some(saved(1))));
        assert_eq!(
            judge_graphics(run(true, 1), Some(&saved(1))),
            (true, Some(saved(2)))
        );
        // Dying at every start is remembered, or every third launch would fail again
        assert_eq!(judge_graphics(run(false, 2), None), (true, Some(saved(2))));
        assert_eq!(judge_graphics(run(false, 0), Some(&saved(2))), (true, None));
        // Other versions, including the format they used, don't count
        assert_eq!(
            judge_graphics(run(false, 0), Some("0.0.1 2")),
            (false, None)
        );
        assert_eq!(judge_graphics(run(false, 0), Some(VERSION)), (false, None));
    }

    #[test]
    fn old_reports_are_trimmed() {
        let dir = temp_dir("report");
        let path = dir.join("crash.log");
        std::fs::write(&path, vec![b'x'; MAX_REPORT_BYTES as usize + 1]).unwrap();
        trim_report(&path);
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            MAX_REPORT_BYTES / 2
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
