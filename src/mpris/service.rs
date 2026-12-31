use anyhow::Result;
#[cfg(target_os = "linux")]
use mpris_server::zbus::{self, fdo};
#[cfg(target_os = "linux")]
pub use mpris_server::{LoopStatus, PlaybackStatus};
#[cfg(target_os = "linux")]
use mpris_server::{
    Metadata, PlaybackRate, PlayerInterface, Property, RootInterface, Server, Time, TrackId, Volume,
};

#[cfg(not(target_os = "linux"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    Stopped,
}

#[cfg(not(target_os = "linux"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopStatus {
    None,
    Track,
    Playlist,
}

#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(target_os = "linux")]
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedSender;
#[cfg(target_os = "linux")]
use tracing::{error, info};

use crate::models::track::Track;

#[derive(Debug, Clone)]
pub enum MprisCommand {
    Raise,
    Play,
    Pause,
    PlayPause,
    Next,
    Previous,
    Stop,
    Seek(i64),        // Relative seek offset in ms
    SetPosition(u64), // Absolute target position in ms
    SetVolume(f64),
    SetShuffle(bool),
    SetLoopStatus(LoopStatus),
    Quit,
}

#[cfg(target_os = "linux")]
#[derive(Clone)]
pub struct MprisHandler {
    cmd_tx: UnboundedSender<MprisCommand>,
    playback_status: Arc<Mutex<PlaybackStatus>>,
    current_track: Arc<Mutex<Option<Track>>>,
    current_volume: Arc<Mutex<f64>>,
    current_position_us: Arc<AtomicU64>,
    loop_status: Arc<Mutex<LoopStatus>>,
    shuffle: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(target_os = "linux")]
impl MprisHandler {
    pub fn new(cmd_tx: UnboundedSender<MprisCommand>) -> Self {
        Self {
            cmd_tx,
            playback_status: Arc::new(Mutex::new(PlaybackStatus::Stopped)),
            current_track: Arc::new(Mutex::new(None)),
            current_volume: Arc::new(Mutex::new(1.0)),
            current_position_us: Arc::new(AtomicU64::new(0)),
            loop_status: Arc::new(Mutex::new(LoopStatus::None)),
            shuffle: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    pub fn set_playback_status(&self, status: PlaybackStatus) {
        *self.playback_status.lock().unwrap() = status;
    }

    pub fn set_track(&self, track: Option<Track>) {
        *self.current_track.lock().unwrap() = track;
    }

    pub fn set_volume(&self, vol: f64) {
        *self.current_volume.lock().unwrap() = vol;
    }

    pub fn set_position_micros(&self, pos_us: u64) {
        self.current_position_us.store(pos_us, Ordering::Relaxed);
    }
}

#[cfg(target_os = "linux")]
fn build_metadata(track: Option<&Track>) -> Metadata {
    if let Some(t) = track {
        let mut b = Metadata::builder()
            .title(&t.title)
            .artist(vec![t.artist_name().to_string()])
            .length(Time::from_micros((t.duration * 1000) as i64));

        if let Ok(obj_path) =
            zbus::ObjectPath::try_from(format!("/org/mpris/MediaPlayer2/track/{}", t.id))
        {
            b = b.trackid(TrackId::from(obj_path));
        }

        if let Some(art) = t.best_artwork_url() {
            b = b.art_url(art);
        }
        if let Some(url) = t.permalink_url.as_ref() {
            b = b.url(url.clone());
        }

        b.build()
    } else {
        Metadata::new()
    }
}

#[cfg(target_os = "linux")]
impl RootInterface for MprisHandler {
    async fn raise(&self) -> fdo::Result<()> {
        let _ = self.cmd_tx.send(MprisCommand::Raise);
        Ok(())
    }

    async fn quit(&self) -> fdo::Result<()> {
        let _ = self.cmd_tx.send(MprisCommand::Stop);
        Ok(())
    }

    async fn can_quit(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn set_fullscreen(&self, _fullscreen: bool) -> zbus::Result<()> {
        Ok(())
    }

    async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn has_track_list(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn identity(&self) -> fdo::Result<String> {
        Ok("SoundCloud".to_string())
    }

    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok("soundcloud".to_string())
    }

    async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
        Ok(vec!["https".to_string(), "http".to_string()])
    }

    async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
        Ok(vec![
            "audio/mpeg".to_string(),
            "audio/ogg".to_string(),
            "application/x-mpegURL".to_string(),
        ])
    }
}

#[cfg(target_os = "linux")]
impl PlayerInterface for MprisHandler {
    async fn next(&self) -> fdo::Result<()> {
        let _ = self.cmd_tx.send(MprisCommand::Next);
        Ok(())
    }

    async fn previous(&self) -> fdo::Result<()> {
        let _ = self.cmd_tx.send(MprisCommand::Previous);
        Ok(())
    }

    async fn pause(&self) -> fdo::Result<()> {
        let _ = self.cmd_tx.send(MprisCommand::Pause);
        Ok(())
    }

    async fn play_pause(&self) -> fdo::Result<()> {
        let _ = self.cmd_tx.send(MprisCommand::PlayPause);
        Ok(())
    }

    async fn stop(&self) -> fdo::Result<()> {
        let _ = self.cmd_tx.send(MprisCommand::Stop);
        Ok(())
    }

    async fn play(&self) -> fdo::Result<()> {
        let _ = self.cmd_tx.send(MprisCommand::Play);
        Ok(())
    }

    async fn seek(&self, offset: Time) -> fdo::Result<()> {
        let _ = self
            .cmd_tx
            .send(MprisCommand::Seek(offset.as_micros() / 1000));
        Ok(())
    }

    async fn set_position(&self, _track_id: TrackId, position: Time) -> fdo::Result<()> {
        let pos_ms = (position.as_micros().max(0) / 1000) as u64;
        let _ = self.cmd_tx.send(MprisCommand::SetPosition(pos_ms));
        Ok(())
    }

    async fn open_uri(&self, _uri: String) -> fdo::Result<()> {
        Ok(())
    }

    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        Ok(*self.playback_status.lock().unwrap())
    }

    async fn loop_status(&self) -> fdo::Result<LoopStatus> {
        Ok(*self.loop_status.lock().unwrap())
    }

    async fn set_loop_status(&self, loop_status: LoopStatus) -> zbus::Result<()> {
        *self.loop_status.lock().unwrap() = loop_status;
        let _ = self.cmd_tx.send(MprisCommand::SetLoopStatus(loop_status));
        Ok(())
    }

    async fn rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(PlaybackRate::default())
    }

    async fn set_rate(&self, _rate: PlaybackRate) -> zbus::Result<()> {
        Ok(())
    }

    async fn shuffle(&self) -> fdo::Result<bool> {
        Ok(self.shuffle.load(Ordering::Relaxed))
    }

    async fn set_shuffle(&self, shuffle: bool) -> zbus::Result<()> {
        self.shuffle.store(shuffle, Ordering::Relaxed);
        let _ = self.cmd_tx.send(MprisCommand::SetShuffle(shuffle));
        Ok(())
    }

    async fn metadata(&self) -> fdo::Result<Metadata> {
        let track_guard = self.current_track.lock().unwrap();
        Ok(build_metadata(track_guard.as_ref()))
    }

    async fn volume(&self) -> fdo::Result<Volume> {
        Ok(*self.current_volume.lock().unwrap())
    }

    async fn set_volume(&self, volume: Volume) -> zbus::Result<()> {
        *self.current_volume.lock().unwrap() = volume;
        let _ = self.cmd_tx.send(MprisCommand::SetVolume(volume));
        Ok(())
    }

    async fn position(&self) -> fdo::Result<Time> {
        let us = self.current_position_us.load(Ordering::Relaxed);
        Ok(Time::from_micros(us as i64))
    }

    async fn minimum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn maximum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn can_go_next(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn can_go_previous(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn can_play(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn can_control(&self) -> fdo::Result<bool> {
        Ok(true)
    }
}

#[cfg(target_os = "linux")]
pub struct MprisService {
    pub handler: MprisHandler,
    server: Option<Server<MprisHandler>>,
}

#[cfg(target_os = "linux")]
impl MprisService {
    pub async fn start(cmd_tx: UnboundedSender<MprisCommand>) -> Result<Self> {
        let handler = MprisHandler::new(cmd_tx);
        match Server::new("soundcloud", handler.clone()).await {
            Ok(server) => {
                info!("Registered MPRIS D-Bus interface: org.mpris.MediaPlayer2.soundcloud");
                Ok(Self {
                    handler,
                    server: Some(server),
                })
            }
            Err(e) => {
                error!("Could not register MPRIS D-Bus service: {}", e);
                Ok(Self {
                    handler,
                    server: None,
                })
            }
        }
    }

    pub async fn update_metadata(&self, track: Option<&Track>) {
        self.handler.set_track(track.cloned());
        if let Some(ref server) = self.server {
            let metadata = build_metadata(track);
            let _ = server
                .properties_changed([Property::Metadata(metadata)])
                .await;
        }
    }

    pub async fn update_status(&self, status: PlaybackStatus) {
        self.handler.set_playback_status(status);
        if let Some(ref server) = self.server {
            let _ = server
                .properties_changed([Property::PlaybackStatus(status)])
                .await;
        }
    }

    pub async fn update_shuffle(&self, shuffle: bool) {
        self.handler.shuffle.store(shuffle, Ordering::Relaxed);
        if let Some(ref server) = self.server {
            let _ = server
                .properties_changed([Property::Shuffle(shuffle)])
                .await;
        }
    }

    pub async fn update_loop_status(&self, loop_status: LoopStatus) {
        *self.handler.loop_status.lock().unwrap() = loop_status;
        if let Some(ref server) = self.server {
            let _ = server
                .properties_changed([Property::LoopStatus(loop_status)])
                .await;
        }
    }

    pub async fn emit_seeked(&self, pos_us: u64) {
        self.handler.set_position_micros(pos_us);
        if let Some(ref server) = self.server {
            let time = Time::from_micros(pos_us as i64);
            let _ = server
                .emit(mpris_server::Signal::Seeked { position: time })
                .await;
        }
    }
}

#[cfg(target_os = "windows")]
mod win_smtc {
    use super::*;
    use souvlaki::{
        MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
        PlatformConfig,
    };
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tracing::{info, warn};

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        hbr_background: *mut c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: *mut c_void,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
        l_private: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: Hwnd,
            h_menu: *mut c_void,
            h_instance: Hinstance,
            lp_param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(h_wnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn GetMessageW(
            lp_msg: *mut Msg,
            h_wnd: Hwnd,
            w_msg_filter_min: u32,
            w_msg_filter_max: u32,
        ) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
    }

    const WM_APP_OP: u32 = 0x8001;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn PostMessageW(h_wnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> i32;
    }

    struct SendHwnd(Hwnd);
    unsafe impl Send for SendHwnd {}
    unsafe impl Sync for SendHwnd {}

    #[derive(Clone)]
    pub struct MprisHandler {
        playback_status: Arc<Mutex<PlaybackStatus>>,
        current_position_us: Arc<AtomicU64>,
    }

    impl MprisHandler {
        pub fn new() -> Self {
            Self {
                playback_status: Arc::new(Mutex::new(PlaybackStatus::Stopped)),
                current_position_us: Arc::new(AtomicU64::new(0)),
            }
        }

        pub fn set_playback_status(&self, status: PlaybackStatus) {
            *self.playback_status.lock().unwrap() = status;
        }

        pub fn set_track(&self, _track: Option<Track>) {}
        pub fn set_volume(&self, _vol: f64) {}

        pub fn set_position_micros(&self, pos_us: u64) {
            self.current_position_us.store(pos_us, Ordering::Relaxed);
        }
    }

    enum SmtcOp {
        Metadata(Option<Track>),
        Status(PlaybackStatus, u64),
        Seeked(PlaybackStatus, u64),
    }

    pub struct MprisService {
        pub handler: MprisHandler,
        op_tx: std::sync::mpsc::Sender<SmtcOp>,
        hwnd: Option<SendHwnd>,
    }

    impl MprisService {
        pub async fn start(cmd_tx: UnboundedSender<MprisCommand>) -> Result<Self> {
            let handler = MprisHandler::new();
            let (op_tx, op_rx) = std::sync::mpsc::channel::<SmtcOp>();
            let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<SendHwnd>>(1);

            std::thread::spawn(move || {
                // Initialize COM/WinRT STA on this dedicated SMTC message-pump thread
                unsafe {
                    CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
                }

                let class_name: Vec<u16> = "CloudPulseSmtcWindow\0".encode_utf16().collect();
                let window_name: Vec<u16> = "SoundCloud\0".encode_utf16().collect();
                let h_instance = unsafe { GetModuleHandleW(std::ptr::null()) };
                let wc = WndClassExW {
                    cb_size: std::mem::size_of::<WndClassExW>() as u32,
                    style: 0,
                    lpfn_wnd_proc: Some(DefWindowProcW),
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance,
                    h_icon: std::ptr::null_mut(),
                    h_cursor: std::ptr::null_mut(),
                    hbr_background: std::ptr::null_mut(),
                    lpsz_menu_name: std::ptr::null(),
                    lpsz_class_name: class_name.as_ptr(),
                    h_icon_sm: std::ptr::null_mut(),
                };
                unsafe { RegisterClassExW(&wc) };
                // NOTE: hWndParent MUST be NULL (hidden top-level window), NOT HWND_MESSAGE,
                // because ISystemMediaTransportControlsInterop::GetForWindow rejects message-only windows.
                let hwnd = unsafe {
                    CreateWindowExW(
                        0,
                        class_name.as_ptr(),
                        window_name.as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        h_instance,
                        std::ptr::null_mut(),
                    )
                };

                if hwnd.is_null() {
                    let _ =
                        ready_tx.send(Err(anyhow::anyhow!("Failed to create SMTC message window")));
                    return;
                }

                let config = PlatformConfig {
                    dbus_name: "soundcloud",
                    display_name: "SoundCloud",
                    hwnd: Some(hwnd),
                };

                let mut controls = match MediaControls::new(config) {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = ready_tx.send(Err(anyhow::anyhow!(
                            "Failed to initialize Windows SMTC: {:?}",
                            e
                        )));
                        return;
                    }
                };

                if let Err(e) = controls.attach(move |event: MediaControlEvent| {
                    let cmd = match event {
                        MediaControlEvent::Play => Some(MprisCommand::Play),
                        MediaControlEvent::Pause => Some(MprisCommand::Pause),
                        MediaControlEvent::Toggle => Some(MprisCommand::PlayPause),
                        MediaControlEvent::Next => Some(MprisCommand::Next),
                        MediaControlEvent::Previous => Some(MprisCommand::Previous),
                        MediaControlEvent::Stop => Some(MprisCommand::Stop),
                        MediaControlEvent::SetPosition(pos) => {
                            Some(MprisCommand::SetPosition(pos.0.as_millis() as u64))
                        }
                        MediaControlEvent::Seek(dir) => {
                            let signed = match dir {
                                souvlaki::SeekDirection::Forward => 10_000,
                                souvlaki::SeekDirection::Backward => -10_000,
                            };
                            Some(MprisCommand::Seek(signed))
                        }
                        MediaControlEvent::SeekBy(dir, dur) => {
                            let ms = dur.as_millis() as i64;
                            let signed = match dir {
                                souvlaki::SeekDirection::Forward => ms,
                                souvlaki::SeekDirection::Backward => -ms,
                            };
                            Some(MprisCommand::Seek(signed))
                        }
                        MediaControlEvent::Raise => Some(MprisCommand::Raise),
                        _ => None,
                    };
                    if let Some(c) = cmd {
                        let _ = cmd_tx.send(c);
                    }
                }) {
                    let _ = ready_tx.send(Err(anyhow::anyhow!(
                        "Failed to attach Windows SMTC handler: {:?}",
                        e
                    )));
                    return;
                }

                info!("Windows System Media Transport Controls (SMTC) initialized");
                let _ = ready_tx.send(Ok(SendHwnd(hwnd)));

                let mut msg = unsafe { std::mem::zeroed::<Msg>() };
                unsafe {
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        if msg.hwnd == hwnd && msg.message == WM_APP_OP {
                            while let Ok(op) = op_rx.try_recv() {
                                match op {
                                    SmtcOp::Metadata(track_opt) => {
                                        if let Some(t) = track_opt {
                                            let cover =
                                                t.best_artwork_url().or_else(|| t.thumbnail_url());
                                            let dur = if t.duration > 0 {
                                                Some(Duration::from_millis(t.duration))
                                            } else {
                                                None
                                            };
                                            let res = controls.set_metadata(MediaMetadata {
                                                title: Some(&t.title),
                                                artist: Some(t.artist_name()),
                                                album: Some("SoundCloud"),
                                                duration: dur,
                                                cover_url: cover.as_deref(),
                                            });
                                            if let Err(e) = res {
                                                warn!(
                                                    "Windows SMTC set_metadata with cover failed ({:?}), retrying without cover",
                                                    e
                                                );
                                                let _ = controls.set_metadata(MediaMetadata {
                                                    title: Some(&t.title),
                                                    artist: Some(t.artist_name()),
                                                    album: Some("SoundCloud"),
                                                    duration: dur,
                                                    cover_url: None,
                                                });
                                            }
                                        } else {
                                            let _ = controls.set_metadata(MediaMetadata::default());
                                        }
                                    }
                                    SmtcOp::Status(status, pos_us)
                                    | SmtcOp::Seeked(status, pos_us) => {
                                        let pos =
                                            Some(MediaPosition(Duration::from_micros(pos_us)));
                                        let pb = match status {
                                            PlaybackStatus::Playing => {
                                                MediaPlayback::Playing { progress: pos }
                                            }
                                            PlaybackStatus::Paused => {
                                                MediaPlayback::Paused { progress: pos }
                                            }
                                            PlaybackStatus::Stopped => MediaPlayback::Stopped,
                                        };
                                        let _ = controls.set_playback(pb);
                                    }
                                }
                            }
                        } else {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                }
            });

            let hwnd = match ready_rx.recv() {
                Ok(Ok(h)) => Some(h),
                Ok(Err(e)) => {
                    warn!("Windows SMTC unavailable: {}", e);
                    None
                }
                Err(_) => {
                    warn!("Windows SMTC thread exited during initialization");
                    None
                }
            };

            Ok(Self {
                handler,
                op_tx,
                hwnd,
            })
        }

        fn send_op(&self, op: SmtcOp) {
            let _ = self.op_tx.send(op);
            if let Some(ref h) = self.hwnd {
                unsafe {
                    PostMessageW(h.0, WM_APP_OP, 0, 0);
                }
            }
        }

        pub async fn update_metadata(&self, track: Option<&Track>) {
            self.send_op(SmtcOp::Metadata(track.cloned()));
        }

        pub async fn update_status(&self, status: PlaybackStatus) {
            self.handler.set_playback_status(status);
            let pos_us = self.handler.current_position_us.load(Ordering::Relaxed);
            self.send_op(SmtcOp::Status(status, pos_us));
        }

        pub async fn update_shuffle(&self, _shuffle: bool) {}

        pub async fn update_loop_status(&self, _loop_status: LoopStatus) {}

        pub async fn emit_seeked(&self, pos_us: u64) {
            self.handler.set_position_micros(pos_us);
            let status = *self.handler.playback_status.lock().unwrap();
            self.send_op(SmtcOp::Seeked(status, pos_us));
        }
    }
}

#[cfg(target_os = "windows")]
pub use win_smtc::{MprisHandler, MprisService};

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[derive(Clone, Default)]
pub struct MprisHandler;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl MprisHandler {
    pub fn set_playback_status(&self, _status: PlaybackStatus) {}
    pub fn set_track(&self, _track: Option<Track>) {}
    pub fn set_volume(&self, _vol: f64) {}
    pub fn set_position_micros(&self, _pos_us: u64) {}
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub struct MprisService {
    pub handler: MprisHandler,
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl MprisService {
    pub async fn start(_cmd_tx: UnboundedSender<MprisCommand>) -> Result<Self> {
        Ok(Self {
            handler: MprisHandler,
        })
    }

    pub async fn update_metadata(&self, _track: Option<&Track>) {}

    pub async fn update_status(&self, _status: PlaybackStatus) {}

    pub async fn update_shuffle(&self, _shuffle: bool) {}

    pub async fn update_loop_status(&self, _loop_status: LoopStatus) {}

    pub async fn emit_seeked(&self, _pos_us: u64) {}
}
