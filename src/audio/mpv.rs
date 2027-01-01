use anyhow::{Context, Result, bail};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tracing::{debug, info, warn};

#[cfg(unix)]
pub type IpcWriter = std::os::unix::net::UnixStream;
#[cfg(unix)]
pub type IpcReader = std::os::unix::net::UnixStream;

#[cfg(windows)]
mod win_pipe {
    use std::ffi::c_void;
    use std::io::{self, Read, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::Arc;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const WAIT_TIMEOUT: u32 = 258;
    /// Commands are sent from the UI thread, so a hung mpv must not hang the window. Same limit as
    /// the Unix socket.
    const WRITE_TIMEOUT_MS: u32 = 2000;
    const ERROR_BROKEN_PIPE: u32 = 109;
    const ERROR_PIPE_BUSY: u32 = 231;
    const ERROR_NO_DATA: u32 = 232;
    const ERROR_PIPE_NOT_CONNECTED: u32 = 233;
    const ERROR_MORE_DATA: u32 = 234;
    const ERROR_OPERATION_ABORTED: u32 = 995;
    const ERROR_IO_PENDING: u32 = 997;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: Handle,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *const c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: Handle,
        ) -> Handle;
        fn WaitNamedPipeW(lp_named_pipe_name: *const u16, n_time_out: u32) -> i32;
        fn ReadFile(
            h_file: Handle,
            lp_buffer: *mut u8,
            n_number_of_bytes_to_read: u32,
            lp_number_of_bytes_read: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn WriteFile(
            h_file: Handle,
            lp_buffer: *const u8,
            n_number_of_bytes_to_write: u32,
            lp_number_of_bytes_written: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn CreateEventW(
            lp_event_attributes: *const c_void,
            b_manual_reset: i32,
            b_initial_state: i32,
            lp_name: *const u16,
        ) -> Handle;
        fn ResetEvent(h_event: Handle) -> i32;
        fn GetOverlappedResult(
            h_file: Handle,
            lp_overlapped: *mut Overlapped,
            lp_number_of_bytes_transferred: *mut u32,
            b_wait: i32,
        ) -> i32;
        fn GetOverlappedResultEx(
            h_file: Handle,
            lp_overlapped: *mut Overlapped,
            lp_number_of_bytes_transferred: *mut u32,
            dw_milliseconds: u32,
            b_alertable: i32,
        ) -> i32;
        fn CancelIoEx(h_file: Handle, lp_overlapped: *mut Overlapped) -> i32;
        fn CloseHandle(h_object: Handle) -> i32;
        fn GetLastError() -> u32;
    }

    struct WinPipeHandle {
        handle: Handle,
    }

    // Overlapped Win32 named pipe HANDLE supports concurrent full-duplex ReadFile/WriteFile
    // across threads when each call uses its own independent OVERLAPPED + h_event.
    unsafe impl Send for WinPipeHandle {}
    unsafe impl Sync for WinPipeHandle {}

    impl Drop for WinPipeHandle {
        fn drop(&mut self) {
            unsafe {
                CancelIoEx(self.handle, null_mut());
                CloseHandle(self.handle);
            }
        }
    }

    pub struct WinPipeReader {
        pipe: Arc<WinPipeHandle>,
        event: Handle,
    }

    unsafe impl Send for WinPipeReader {}

    impl Drop for WinPipeReader {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.event);
            }
        }
    }

    pub struct WinPipeWriter {
        pipe: Arc<WinPipeHandle>,
        event: Handle,
    }

    unsafe impl Send for WinPipeWriter {}

    impl Drop for WinPipeWriter {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.event);
            }
        }
    }

    pub fn connect(pipe_path: &str) -> io::Result<(WinPipeWriter, WinPipeReader)> {
        let wide: Vec<u16> = std::ffi::OsStr::new(pipe_path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let mut handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };

        if handle == INVALID_HANDLE_VALUE && unsafe { GetLastError() } == ERROR_PIPE_BUSY {
            unsafe {
                WaitNamedPipeW(wide.as_ptr(), 200);
                handle = CreateFileW(
                    wide.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    null_mut(),
                );
            }
        }

        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }

        let pipe = Arc::new(WinPipeHandle { handle });
        let write_event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if write_event.is_null() {
            return Err(io::Error::last_os_error());
        }
        let read_event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if read_event.is_null() {
            let err = io::Error::last_os_error();
            unsafe {
                CloseHandle(write_event);
            }
            return Err(err);
        }

        Ok((
            WinPipeWriter {
                pipe: Arc::clone(&pipe),
                event: write_event,
            },
            WinPipeReader {
                pipe,
                event: read_event,
            },
        ))
    }

    fn finish_overlapped(handle: Handle, ov: &mut Overlapped, is_read: bool) -> io::Result<usize> {
        let mut transferred: u32 = 0;
        if !is_read {
            let done =
                unsafe { GetOverlappedResultEx(handle, ov, &mut transferred, WRITE_TIMEOUT_MS, 0) };
            if done == 0 && unsafe { GetLastError() } == WAIT_TIMEOUT {
                unsafe {
                    CancelIoEx(handle, ov);
                    // The system still owns `ov` and the buffer until the cancellation completes
                    GetOverlappedResult(handle, ov, &mut transferred, 1);
                }
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
        let ok = unsafe { GetOverlappedResult(handle, ov, &mut transferred, 1) };
        if ok != 0 {
            return Ok(transferred as usize);
        }
        let code = unsafe { GetLastError() };
        if is_read && code == ERROR_MORE_DATA && transferred > 0 {
            return Ok(transferred as usize);
        }
        if matches!(
            code,
            ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED | ERROR_OPERATION_ABORTED
        ) {
            return if is_read {
                Ok(0)
            } else {
                Err(io::Error::from_raw_os_error(code as i32))
            };
        }
        Err(io::Error::from_raw_os_error(code as i32))
    }

    impl Read for WinPipeReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            unsafe {
                ResetEvent(self.event);
            }
            let mut ov = Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: self.event,
            };
            let chunk = buf.len().min(u32::MAX as usize) as u32;
            let ok = unsafe {
                ReadFile(
                    self.pipe.handle,
                    buf.as_mut_ptr(),
                    chunk,
                    null_mut(),
                    &mut ov as *mut Overlapped as *mut c_void,
                )
            };
            if ok != 0 {
                return finish_overlapped(self.pipe.handle, &mut ov, true);
            }
            let code = unsafe { GetLastError() };
            if code == ERROR_IO_PENDING {
                return finish_overlapped(self.pipe.handle, &mut ov, true);
            }
            if matches!(
                code,
                ERROR_BROKEN_PIPE
                    | ERROR_NO_DATA
                    | ERROR_PIPE_NOT_CONNECTED
                    | ERROR_OPERATION_ABORTED
            ) {
                return Ok(0);
            }
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }

    impl Write for WinPipeWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            unsafe {
                ResetEvent(self.event);
            }
            let mut ov = Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: self.event,
            };
            let chunk = buf.len().min(u32::MAX as usize) as u32;
            let ok = unsafe {
                WriteFile(
                    self.pipe.handle,
                    buf.as_ptr(),
                    chunk,
                    null_mut(),
                    (&raw mut ov).cast(),
                )
            };
            if ok != 0 {
                return finish_overlapped(self.pipe.handle, &mut ov, false);
            }
            let code = unsafe { GetLastError() };
            if code == ERROR_IO_PENDING {
                return finish_overlapped(self.pipe.handle, &mut ov, false);
            }
            Err(io::Error::from_raw_os_error(code as i32))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
}

#[cfg(windows)]
pub type IpcWriter = win_pipe::WinPipeWriter;
#[cfg(windows)]
pub type IpcReader = win_pipe::WinPipeReader;

fn connect_ipc(sock_path: &str) -> std::io::Result<(IpcWriter, IpcReader)> {
    #[cfg(unix)]
    {
        let writer = std::os::unix::net::UnixStream::connect(sock_path)?;
        let _ = writer.set_read_timeout(None);
        let _ = writer.set_write_timeout(Some(Duration::from_secs(2)));
        let reader = writer.try_clone()?;
        let _ = reader.set_read_timeout(None);
        Ok((writer, reader))
    }
    #[cfg(windows)]
    {
        win_pipe::connect(sock_path)
    }
}

/// Why mpv stopped producing audio without being asked to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackEnd {
    /// The track played to its natural end.
    Finished,
    /// Network/decoder failure, or the mpv process itself died.
    Failed(String),
}

pub type EndCallback = Box<dyn Fn(PlaybackEnd) + Send + Sync + 'static>;

pub struct MpvDriver {
    process: Mutex<Option<Child>>,
    sock_path: String,
    cmd_stream: Arc<Mutex<Option<IpcWriter>>>,
    position_ms: Arc<AtomicU64>,
    duration_ms: Arc<AtomicU64>,
    is_playing: Arc<AtomicBool>,
    is_paused: Arc<AtomicBool>,
    has_file: Arc<AtomicBool>,
    speed: Arc<AtomicU64>,
    pending_start_seek_ms: Arc<AtomicU64>,
    suppress_pos_until_ms: Arc<AtomicU64>,
    suppress_pause_until_ms: Arc<AtomicU64>,
    seeking_in_flight: Arc<AtomicBool>,
    explicit_stop: Arc<AtomicBool>,
    eof_cb: Arc<Mutex<Option<EndCallback>>>,
    /// Cleared when the IPC connection closes, i.e. the mpv process is gone.
    alive: Arc<AtomicBool>,
    /// Set before we quit mpv ourselves so the reader thread does not report a crash.
    shutting_down: Arc<AtomicBool>,
}

fn epoch_ms_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Makes Windows stop mpv when this app ends, even by crashing. Otherwise the music would play on
/// with nothing left to stop it. Linux does the same through `PR_SET_PDEATHSIG`.
#[cfg(windows)]
fn end_with_this_app(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `limits` matches the information class and its size, and outlives the call. The job
    // is left open on purpose: Windows closes it, and with it mpv, when this process ends.
    let tied = unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        !job.is_null()
            && SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ) != 0
            && AssignProcessToJobObject(job, child.as_raw_handle()) != 0
    };
    if !tied {
        warn!("mpv would keep playing if the app crashed");
    }
}

impl MpvDriver {
    pub fn new() -> Result<Self> {
        let rand_id = fastrand::u64(..);
        #[cfg(windows)]
        let sock_path = format!(
            r"\\.\pipe\cloudpulse_mpv_{}_{}",
            std::process::id(),
            rand_id
        );

        #[cfg(unix)]
        let sock_path = {
            let runtime_dir = crate::paths::runtime_dir();
            let path = runtime_dir
                .join(format!(
                    "cloudpulse_mpv_{}_{}.sock",
                    std::process::id(),
                    rand_id
                ))
                .to_string_lossy()
                .to_string();
            let _ = std::fs::remove_file(&path);
            path
        };

        let mut mpv_path = std::path::PathBuf::from("mpv");
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let local_mpv = dir.join(if cfg!(windows) { "mpv.exe" } else { "mpv" });
            if local_mpv.exists() {
                mpv_path = local_mpv;
            }
        }

        info!("Spawning MPV process: {:?} (ipc: {})", mpv_path, sock_path);
        let mut cmd = Command::new(&mpv_path);
        cmd.arg("--idle=yes")
            .arg("--no-video")
            .arg("--vo=null")
            .arg("--no-config")
            .arg("--load-scripts=no")
            .arg("--ytdl=no")
            .arg(format!("--input-ipc-server={}", sock_path))
            .arg("--audio-buffer=0.2")
            .arg("--demuxer-max-bytes=24M")
            .arg("--demuxer-max-back-bytes=6M")
            .arg("--network-timeout=15")
            .arg("--volume-max=150")
            .arg("--user-agent=Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36")
            .arg("--force-window=no")
            .arg("--terminal=no")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
            cmd.arg("--ao=wasapi");
            let mpv_log = crate::paths::data_dir().join("mpv.log");
            let _ = std::fs::create_dir_all(crate::paths::data_dir());
            cmd.arg(format!("--log-file={}", mpv_log.to_string_lossy()));
            cmd.arg("--msg-level=all=warn");
        }

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.arg("--ao=pipewire,pulse,alsa");
            unsafe {
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    Ok(())
                });
            }
        }

        let mut child = cmd
            .spawn()
            .context("Failed to spawn mpv background process")?;
        #[cfg(windows)]
        end_with_this_app(&child);

        // Wait up to 15 seconds for IPC socket/pipe creation, failing early if mpv exits. Right after
        // a computer starts, loading mpv alone can take several
        let mut connected_cmd = None;
        for _ in 0..750 {
            if let Ok(pair) = connect_ipc(&sock_path) {
                connected_cmd = Some(pair);
                break;
            }
            if let Ok(Some(status)) = child.try_wait() {
                bail!("mpv process exited prematurely during startup ({})", status);
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        let Some((mut cmd_stream, reader_stream)) = connected_cmd else {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Timed out connecting to mpv IPC socket");
        };

        // Register property observers on connected IPC stream
        let obs1 = serde_json::json!({"command": ["observe_property", 1, "time-pos"]}).to_string();
        let obs2 = serde_json::json!({"command": ["observe_property", 2, "pause"]}).to_string();
        let obs3 = serde_json::json!({"command": ["observe_property", 3, "duration"]}).to_string();
        let _ = cmd_stream.write_all(format!("{}\n{}\n{}\n", obs1, obs2, obs3).as_bytes());

        let cmd_stream_arc: Arc<Mutex<Option<IpcWriter>>> = Arc::new(Mutex::new(Some(cmd_stream)));

        let position_ms = Arc::new(AtomicU64::new(0));
        let duration_ms = Arc::new(AtomicU64::new(0));
        let is_playing = Arc::new(AtomicBool::new(false));
        let is_paused = Arc::new(AtomicBool::new(false));
        let has_file = Arc::new(AtomicBool::new(false));
        let speed = Arc::new(AtomicU64::new(1000));
        let pending_start_seek_ms = Arc::new(AtomicU64::new(0));
        let suppress_pos_until_ms = Arc::new(AtomicU64::new(0));
        let suppress_pause_until_ms = Arc::new(AtomicU64::new(0));
        let seeking_in_flight = Arc::new(AtomicBool::new(false));
        let explicit_stop = Arc::new(AtomicBool::new(false));
        let eof_cb: Arc<Mutex<Option<EndCallback>>> = Arc::new(Mutex::new(None));

        let alive = Arc::new(AtomicBool::new(true));
        let shutting_down = Arc::new(AtomicBool::new(false));

        let alive_arc = Arc::clone(&alive);
        let shutdown_arc = Arc::clone(&shutting_down);
        let pos_arc = Arc::clone(&position_ms);
        let dur_arc = Arc::clone(&duration_ms);
        let play_arc = Arc::clone(&is_playing);
        let pause_arc = Arc::clone(&is_paused);
        let has_file_arc = Arc::clone(&has_file);
        let pending_seek_arc = Arc::clone(&pending_start_seek_ms);
        let suppress_pos_arc = Arc::clone(&suppress_pos_until_ms);
        let suppress_pause_arc = Arc::clone(&suppress_pause_until_ms);
        let seeking_arc = Arc::clone(&seeking_in_flight);
        let explicit_stop_arc = Arc::clone(&explicit_stop);
        let cb_arc = Arc::clone(&eof_cb);
        let reader_cmd_stream = Arc::clone(&cmd_stream_arc);

        // Dedicated event reader thread
        std::thread::spawn(move || {
            let reader = BufReader::new(reader_stream);
            for line_res in reader.lines() {
                match line_res {
                    Ok(line) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }

                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
                            // Check property change events
                            if val.get("event").and_then(|v| v.as_str()) == Some("property-change")
                            {
                                match val.get("name").and_then(|v| v.as_str()) {
                                    Some("time-pos") => {
                                        if let Some(secs) = val.get("data").and_then(|d| d.as_f64())
                                        {
                                            let now = epoch_ms_now();
                                            let waiting_start =
                                                pending_seek_arc.load(Ordering::Relaxed) > 0;
                                            let suppressed =
                                                now < suppress_pos_arc.load(Ordering::Relaxed);
                                            if !waiting_start && !suppressed {
                                                seeking_arc.store(false, Ordering::Relaxed);
                                                pos_arc.store(
                                                    (secs.max(0.0) * 1000.0) as u64,
                                                    Ordering::Relaxed,
                                                );
                                            }
                                        }
                                    }
                                    Some("duration") => {
                                        if let Some(secs) = val.get("data").and_then(|d| d.as_f64())
                                        {
                                            dur_arc.store(
                                                (secs.max(0.0) * 1000.0) as u64,
                                                Ordering::Relaxed,
                                            );
                                        }
                                    }
                                    Some("pause") => {
                                        if let Some(paused) =
                                            val.get("data").and_then(|d| d.as_bool())
                                            && epoch_ms_now()
                                                >= suppress_pause_arc.load(Ordering::Relaxed)
                                        {
                                            pause_arc.store(paused, Ordering::Relaxed);
                                            if has_file_arc.load(Ordering::Relaxed) {
                                                play_arc.store(!paused, Ordering::Relaxed);
                                            } else {
                                                // When idle with no file loaded, never report playing!
                                                play_arc.store(false, Ordering::Relaxed);
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }

                            let event_name = val.get("event").and_then(|v| v.as_str());
                            if event_name == Some("playback-restart")
                                && seeking_arc.swap(false, Ordering::Relaxed)
                            {
                                // Seek completed in demuxer/decoder; allow fresh time-pos after a short settle window
                                suppress_pos_arc.store(epoch_ms_now() + 100, Ordering::Relaxed);
                            }

                            if event_name == Some("start-file") || event_name == Some("file-loaded")
                            {
                                explicit_stop_arc.store(false, Ordering::Relaxed);
                                has_file_arc.store(true, Ordering::Relaxed);
                                let paused_now = pause_arc.load(Ordering::Relaxed);
                                play_arc.store(!paused_now, Ordering::Relaxed);

                                if event_name == Some("file-loaded") {
                                    let target_ms = pending_seek_arc.swap(0, Ordering::Relaxed);
                                    if target_ms > 0 {
                                        seeking_arc.store(true, Ordering::Relaxed);
                                        suppress_pos_arc
                                            .store(epoch_ms_now() + 2000, Ordering::Relaxed);
                                        pos_arc.store(target_ms, Ordering::Relaxed);
                                        let secs = target_ms as f64 / 1000.0;
                                        let seek_cmd = serde_json::json!({
                                            "command": ["seek", secs, "absolute+exact"]
                                        })
                                        .to_string();
                                        if let Ok(mut guard) = reader_cmd_stream.lock()
                                            && let Some(ref mut w) = *guard
                                        {
                                            let _ =
                                                w.write_all(format!("{}\n", seek_cmd).as_bytes());
                                        }
                                    } else {
                                        suppress_pos_arc
                                            .store(epoch_ms_now() + 120, Ordering::Relaxed);
                                    }
                                }
                            }

                            // Check end-file event (ignore "stop"/"redirect" from replacing an active track)
                            if event_name == Some("end-file") {
                                let reason =
                                    val.get("reason").and_then(|v| v.as_str()).unwrap_or("");
                                if reason == "eof" {
                                    seeking_arc.store(false, Ordering::Relaxed);
                                    has_file_arc.store(false, Ordering::Relaxed);
                                    play_arc.store(false, Ordering::Relaxed);
                                    pause_arc.store(false, Ordering::Relaxed);
                                    pos_arc.store(0, Ordering::Relaxed);
                                    debug!("MPV reached EOF on current stream");
                                    if let Ok(guard) = cb_arc.lock()
                                        && let Some(ref cb) = *guard
                                    {
                                        cb(PlaybackEnd::Finished);
                                    }
                                } else if reason == "error" {
                                    seeking_arc.store(false, Ordering::Relaxed);
                                    has_file_arc.store(false, Ordering::Relaxed);
                                    play_arc.store(false, Ordering::Relaxed);
                                    pause_arc.store(false, Ordering::Relaxed);
                                    pos_arc.store(0, Ordering::Relaxed);
                                    let file_err = val
                                        .get("file_error")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("unknown");
                                    tracing::error!(
                                        "MPV end-file due to playback error (file_error: {}): {}",
                                        file_err,
                                        val
                                    );
                                    if let Ok(guard) = cb_arc.lock()
                                        && let Some(ref cb) = *guard
                                    {
                                        cb(PlaybackEnd::Failed(file_err.to_string()));
                                    }
                                } else if explicit_stop_arc.swap(false, Ordering::Relaxed) {
                                    seeking_arc.store(false, Ordering::Relaxed);
                                    has_file_arc.store(false, Ordering::Relaxed);
                                    play_arc.store(false, Ordering::Relaxed);
                                    pause_arc.store(false, Ordering::Relaxed);
                                    pos_arc.store(0, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        debug!("MPV event reader closed: {}", e);
                        break;
                    }
                }
            }

            // The connection only closes when mpv exits: never keep reporting "playing"
            alive_arc.store(false, Ordering::SeqCst);
            let was_loaded = has_file_arc.swap(false, Ordering::SeqCst);
            play_arc.store(false, Ordering::Relaxed);
            pause_arc.store(false, Ordering::Relaxed);
            seeking_arc.store(false, Ordering::Relaxed);
            pos_arc.store(0, Ordering::Relaxed);
            if !shutdown_arc.load(Ordering::SeqCst) {
                warn!("mpv exited unexpectedly");
                if was_loaded
                    && let Ok(guard) = cb_arc.lock()
                    && let Some(ref cb) = *guard
                {
                    cb(PlaybackEnd::Failed("mpv exited unexpectedly".to_string()));
                }
            }
        });

        let driver = Self {
            process: Mutex::new(Some(child)),
            sock_path,
            cmd_stream: cmd_stream_arc,
            position_ms,
            duration_ms,
            is_playing,
            is_paused,
            has_file,
            speed,
            pending_start_seek_ms,
            suppress_pos_until_ms,
            suppress_pause_until_ms,
            seeking_in_flight,
            explicit_stop,
            eof_cb,
            alive,
            shutting_down,
        };

        #[cfg(windows)]
        info!("MPV WASAPI audio backend ready");
        #[cfg(not(windows))]
        info!("MPV hardware-accelerated PipeWire audio backend ready");
        Ok(driver)
    }

    pub fn set_on_end<F: Fn(PlaybackEnd) + Send + Sync + 'static>(&self, f: F) {
        let mut guard = self.eof_cb.lock().unwrap();
        *guard = Some(Box::new(f));
    }

    /// Whether the mpv process is still reachable.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Sends one JSON command. Property observers belong to the original IPC connection, so a
    /// failed write is reported to the caller (which respawns mpv) instead of reconnecting to a
    /// stream that would never deliver position or end-of-file events.
    fn send_command(&self, json_cmd: &str) -> Result<()> {
        if !self.is_alive() {
            bail!("mpv is not running");
        }
        let mut stream_guard = self.cmd_stream.lock().unwrap();
        let stream = stream_guard
            .as_mut()
            .context("mpv IPC connection is closed")?;
        stream
            .write_all(format!("{}\n", json_cmd).as_bytes())
            .context("Failed to send command to mpv IPC socket")
    }

    pub fn load_file(&self, uri: &str, duration_ms: u64, start_pos_ms: u64) -> Result<()> {
        let now = epoch_ms_now();
        self.explicit_stop.store(false, Ordering::Relaxed);
        self.pending_start_seek_ms
            .store(start_pos_ms, Ordering::Relaxed);
        self.seeking_in_flight
            .store(start_pos_ms > 0, Ordering::Relaxed);
        self.suppress_pos_until_ms.store(
            now + if start_pos_ms > 0 { 2500 } else { 450 },
            Ordering::Relaxed,
        );
        self.suppress_pause_until_ms
            .store(now + 200, Ordering::Relaxed);
        self.has_file.store(true, Ordering::Relaxed);
        self.duration_ms.store(duration_ms, Ordering::Relaxed);
        self.position_ms.store(start_pos_ms, Ordering::Relaxed);
        self.is_playing.store(true, Ordering::Relaxed);
        self.is_paused.store(false, Ordering::Relaxed);

        let cmd = serde_json::json!({
            "command": ["loadfile", uri, "replace"]
        })
        .to_string();

        self.send_command(&cmd)?;

        // CRITICAL: Explicitly unpause so the loaded audio immediately starts playing
        let unpause_cmd = serde_json::json!({
            "command": ["set_property", "pause", false]
        })
        .to_string();
        let _ = self.send_command(&unpause_cmd);

        Ok(())
    }

    pub fn pause(&self) {
        self.suppress_pause_until_ms
            .store(epoch_ms_now() + 200, Ordering::Relaxed);
        self.is_playing.store(false, Ordering::Relaxed);
        self.is_paused.store(true, Ordering::Relaxed);
        let cmd = serde_json::json!({
            "command": ["set_property", "pause", true]
        })
        .to_string();
        let _ = self.send_command(&cmd);
    }

    pub fn resume(&self) {
        self.suppress_pause_until_ms
            .store(epoch_ms_now() + 200, Ordering::Relaxed);
        self.is_playing.store(true, Ordering::Relaxed);
        self.is_paused.store(false, Ordering::Relaxed);
        let cmd = serde_json::json!({
            "command": ["set_property", "pause", false]
        })
        .to_string();
        let _ = self.send_command(&cmd);
    }

    pub fn seek(&self, position_ms: u64) -> Result<()> {
        self.pending_start_seek_ms.store(0, Ordering::Relaxed);
        self.seeking_in_flight.store(true, Ordering::Relaxed);
        self.suppress_pos_until_ms
            .store(epoch_ms_now() + 2000, Ordering::Relaxed);
        self.position_ms.store(position_ms, Ordering::Relaxed);
        let secs = position_ms as f64 / 1000.0;
        let cmd = serde_json::json!({
            "command": ["seek", secs, "absolute+exact"]
        })
        .to_string();
        self.send_command(&cmd)?;
        Ok(())
    }

    pub fn set_volume(&self, vol: f64) {
        let pct = (vol * 100.0).clamp(0.0, 150.0);
        let cmd = serde_json::json!({
            "command": ["set_property", "volume", pct]
        })
        .to_string();
        let _ = self.send_command(&cmd);
    }

    pub fn set_speed(&self, speed: f64) {
        let clamped = speed.clamp(0.25, 4.0);
        let cmd = serde_json::json!({
            "command": ["set_property", "speed", clamped]
        })
        .to_string();
        let _ = self.send_command(&cmd);
        self.speed
            .store((clamped * 1000.0) as u64, Ordering::Relaxed);
    }

    pub fn get_speed(&self) -> f64 {
        self.speed.load(Ordering::Relaxed) as f64 / 1000.0
    }

    pub fn set_audio_normalization(&self, enabled: bool) {
        let filter = if enabled {
            "lavfi=[dynaudnorm=f=75:g=25:p=0.95:m=10.0:r=0.9]"
        } else {
            ""
        };
        let cmd = serde_json::json!({
            "command": ["set_property", "af", filter]
        })
        .to_string();
        let _ = self.send_command(&cmd);
    }

    pub fn stop(&self) {
        self.explicit_stop.store(true, Ordering::Relaxed);
        self.pending_start_seek_ms.store(0, Ordering::Relaxed);
        let cmd = serde_json::json!({
            "command": ["stop"]
        })
        .to_string();
        let _ = self.send_command(&cmd);
        self.has_file.store(false, Ordering::Relaxed);
        self.is_playing.store(false, Ordering::Relaxed);
        self.is_paused.store(false, Ordering::Relaxed);
        self.position_ms.store(0, Ordering::Relaxed);
    }

    pub fn get_position_ms(&self) -> u64 {
        self.position_ms.load(Ordering::Relaxed)
    }

    pub fn get_duration_ms(&self) -> u64 {
        self.duration_ms.load(Ordering::Relaxed)
    }

    pub fn is_playing(&self) -> bool {
        self.has_file.load(Ordering::Relaxed) && self.is_playing.load(Ordering::Relaxed)
    }

    pub fn is_paused(&self) -> bool {
        self.has_file.load(Ordering::Relaxed) && self.is_paused.load(Ordering::Relaxed)
    }

    pub fn is_loaded(&self) -> bool {
        self.has_file.load(Ordering::Relaxed)
    }

    pub fn terminate(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let _ = self.send_command("{\"command\": [\"quit\"]}");
        if let Ok(mut child_guard) = self.process.lock()
            && let Some(ref mut child) = *child_guard
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.sock_path);
    }
}

impl Drop for MpvDriver {
    fn drop(&mut self) {
        self.terminate();
    }
}
