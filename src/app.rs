use anyhow::Result;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tracing::{error, info, warn};

use crate::api::client::{Synced, is_network_error, is_unauthorized};
use crate::api::{SoundCloudClient, browser_cookies};
use crate::audio::AudioEngine;
use crate::audio::sleep_timer::SleepTick;
use crate::db::Database;
use crate::history::{History, Place};
use crate::models::track::Track;
use crate::mpris::{MprisCommand, MprisService};
use crate::playback::{self, jump_to_track_position, spawn_play};
use crate::ui::context_menu::QueuePlace;
use crate::ui::window::MainWindow;

pub(crate) type MprisSlot = Rc<RefCell<Option<Rc<MprisService>>>>;

/// Clones the service handle out of its slot so no `RefCell` borrow is ever held across an `.await`.
pub(crate) fn mpris_service(slot: &MprisSlot) -> Option<Rc<MprisService>> {
    slot.borrow().clone()
}

/// Tells the newest async request for a view apart from slower, older ones, whose late responses
/// must not replace what the user is looking at now.
#[derive(Default)]
pub struct LatestRequest(Cell<u64>);

impl LatestRequest {
    pub fn begin(&self) -> u64 {
        self.0.set(self.0.get() + 1);
        self.0.get()
    }

    pub fn is_latest(&self, request: u64) -> bool {
        self.0.get() == request
    }
}

/// A playlist being downloaded. Removing it from the state stops the download.
#[derive(Debug, Clone, Copy)]
pub struct PlaylistJob {
    /// Tells a restarted download apart from the one that was stopped.
    pub run: u64,
    pub done: usize,
    pub total: usize,
}

pub struct AppState {
    pub history: RefCell<History>,
    pub client: SoundCloudClient,
    pub audio: Arc<AudioEngine>,
    pub db: Database,
    pub mpris: MprisSlot,
    pub discord: crate::discord_rpc::DiscordRpc,
    pub current_track: Rc<RefCell<Option<Track>>>,
    pub pending_bookmark_track: Rc<RefCell<Option<Track>>>,
    pub pending_resume_pos: Rc<RefCell<Option<u64>>>,
    pub play_request_counter: std::sync::atomic::AtomicU64,
    pub sleep_timer: crate::audio::sleep_timer::SleepTimer,
    /// True from a play request until its stream starts or fails.
    pub loading_track: Cell<bool>,
    /// Last position reported while playing; survives an mpv or network failure.
    pub last_position: Cell<u64>,
    /// Tracks being downloaded, so a second click can't write to the same file.
    pub downloading: RefCell<std::collections::HashSet<u64>>,
    pub detail_request: LatestRequest,
    pub artist_request: LatestRequest,
    pub stream_request: LatestRequest,
    pub playlist_request: LatestRequest,
    pub messages_request: LatestRequest,
    pub queue_save: LatestRequest,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub tray: Rc<RefCell<Option<Rc<crate::tray::Tray>>>>,
    pub commands: UnboundedSender<MprisCommand>,
    /// Playlist orders waiting to be saved, and playlists being saved right now.
    pub pending_orders: RefCell<std::collections::HashMap<u64, Vec<u64>>>,
    pub saving_orders: RefCell<std::collections::HashSet<u64>>,
    pub download_runs: LatestRequest,
    pub playlist_downloads: RefCell<std::collections::HashMap<u64, PlaylistJob>>,
    pub prepared: RefCell<Option<playback::PreparedTrack>>,
    /// Which track is being prepared, or was.
    pub preparing: Cell<Option<u64>>,
    /// The "session expired" notice is shown once per launch.
    pub session_notice_shown: Cell<bool>,
}

pub struct Application {
    pub state: Rc<AppState>,
    pub window: Rc<MainWindow>,
}

impl Application {
    pub fn new(app: &adw::Application) -> Result<Self> {
        let client = SoundCloudClient::new();
        let audio = Arc::new(AudioEngine::new()?);
        let db = Database::new()?;
        let discord_enabled = db.get_bool_setting("discord_rpc", true);
        let discord = crate::discord_rpc::DiscordRpc::start(discord_enabled);

        let (commands, command_rx) = unbounded_channel();
        let window = Rc::new(MainWindow::new(app));
        let state = Rc::new(AppState {
            history: RefCell::new(History::new(Place::Discover(
                window.stream_view.current_genre(),
            ))),
            client,
            audio,
            db,
            mpris: Rc::new(RefCell::new(None)),
            discord,
            current_track: Rc::new(RefCell::new(None)),
            pending_bookmark_track: Rc::new(RefCell::new(None)),
            pending_resume_pos: Rc::new(RefCell::new(None)),
            play_request_counter: std::sync::atomic::AtomicU64::new(0),
            sleep_timer: Default::default(),
            loading_track: Cell::new(false),
            last_position: Cell::new(0),
            downloading: Default::default(),
            detail_request: Default::default(),
            artist_request: Default::default(),
            stream_request: Default::default(),
            playlist_request: Default::default(),
            messages_request: Default::default(),
            queue_save: Default::default(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            tray: Default::default(),
            commands,
            pending_orders: Default::default(),
            saving_orders: Default::default(),
            download_runs: Default::default(),
            playlist_downloads: Default::default(),
            prepared: Default::default(),
            preparing: Default::default(),
            session_notice_shown: Cell::new(false),
        });

        let application = Self { state, window };

        application.setup_mpris(command_rx);
        application.setup_playback_sync();
        application.setup_audio_events();
        application.wire_player_bar();
        application.wire_views();
        application.load_initial_data();

        let state_close = Rc::clone(&application.state);
        let win_close_req = Rc::clone(&application.window);
        application.window.window().connect_close_request(move |_| {
            if state_close.db.get_bool_setting(BACKGROUND_SETTING, false) {
                continue_in_background(&state_close, &win_close_req);
                glib::Propagation::Stop
            } else {
                shut_down(&state_close, &win_close_req)
            }
        });

        // Register Ctrl+Q global accelerator to terminate completely
        use gtk4::gio::prelude::ActionMapExt;
        let action_quit = gtk4::gio::SimpleAction::new("quit", None);
        let state_quit = Rc::clone(&application.state);
        let win_quit = Rc::clone(&application.window);
        action_quit.connect_activate(move |_, _| shut_down(&state_quit, &win_quit));
        app.add_action(&action_quit);
        app.set_accels_for_action("app.quit", &["<Control>q"]);

        // Register Ctrl+W to dismiss active popovers or close subviews (go back)
        let action_close_view = gtk4::gio::SimpleAction::new("close-view", None);
        let (state_step, win_close) = (
            Rc::clone(&application.state),
            Rc::clone(&application.window),
        );
        action_close_view
            .connect_activate(move |_, _| step_through_history(&state_step, &win_close, false));
        app.add_action(&action_close_view);
        app.set_accels_for_action("app.close-view", &["<Control>w"]);

        // Register Ctrl+B and F9 global accelerators to toggle sidebar
        let action_toggle_sidebar = gtk4::gio::SimpleAction::new("toggle-sidebar", None);
        let sidebar_toggle_act = Rc::clone(&application.window.sidebar());
        let db_toggle = application.state.db.clone();
        action_toggle_sidebar.connect_activate(move |_, _| {
            sidebar_toggle_act.toggle();
            let state_str = if sidebar_toggle_act.is_collapsed() {
                "true"
            } else {
                "false"
            };
            let _ = db_toggle.set_setting("sidebar_collapsed", state_str);
        });
        app.add_action(&action_toggle_sidebar);
        app.set_accels_for_action("app.toggle-sidebar", &["<Control>b", "F9"]);

        // Register Ctrl+M to toggle mini-player mode
        let action_mini = gtk4::gio::SimpleAction::new("toggle-mini", None);
        let win_mini_act = Rc::clone(&application.window);
        action_mini.connect_activate(move |_, _| {
            win_mini_act.toggle_mini_player();
        });
        app.add_action(&action_mini);
        app.set_accels_for_action("app.toggle-mini", &["<Control>m"]);

        // Register F1 and Ctrl+? to show shortcuts modal cheat sheet
        let action_shortcuts = gtk4::gio::SimpleAction::new("shortcuts", None);
        let win_shortcuts = Rc::clone(&application.window);
        action_shortcuts.connect_activate(move |_, _| {
            crate::ui::shortcuts_dialog::show_shortcuts_dialog(win_shortcuts.window());
        });
        app.add_action(&action_shortcuts);
        app.set_accels_for_action("app.shortcuts", &["F1", "<Control>question"]);

        // Register Ctrl+F to focus search bar
        let action_search = gtk4::gio::SimpleAction::new("focus-search", None);
        let state_search = Rc::clone(&application.state);
        let win_search = Rc::clone(&application.window);
        action_search.connect_activate(move |_, _| {
            let place = Place::Search {
                query: win_search.search_view.current_query(),
                filter: win_search.search_view.current_filter(),
            };
            go_to(&state_search, &win_search, place);
            win_search.search_view.focus_search();
        });
        app.add_action(&action_search);
        app.set_accels_for_action("app.focus-search", &["<Control>f"]);

        // Next/previous stay available as app actions. Shift+N and Shift+P are handled in the key
        // controller instead of as accelerators, which would swallow capital N/P in text fields.
        for (name, forward) in [("next-track", true), ("prev-track", false)] {
            let action = gtk4::gio::SimpleAction::new(name, None);
            let state = Rc::clone(&application.state);
            let window = Rc::clone(&application.window);
            action.connect_activate(move |_, _| playback::skip(&state, &window, forward));
            app.add_action(&action);
        }

        application.install_key_controller(application.window.window().upcast_ref(), true);
        application.install_key_controller(application.window.mini_player().window(), false);
        crate::ui::play_key::release_text_on_click(application.window.window());

        // Persist collapse state on mouse click
        let db_col_persist = application.state.db.clone();
        application
            .window
            .sidebar()
            .connect_collapse_changed(move |collapsed| {
                let state_str = if collapsed { "true" } else { "false" };
                let _ = db_col_persist.set_setting("sidebar_collapsed", state_str);
            });

        Ok(application)
    }

    /// Playback shortcuts for one window. Text inputs always receive their keys first.
    fn install_key_controller(&self, target: &gtk4::Window, is_main_window: bool) {
        let state = Rc::clone(&self.state);
        let window = Rc::clone(&self.window);
        let target_weak = target.downgrade();

        let controller = gtk4::EventControllerKey::new();
        controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
        controller.connect_key_pressed(move |_, key, keycode, modifier| {
            let Some(target) = target_weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // As in a browser. Alt with an arrow does nothing in a text field
            let alt = modifier.contains(gdk4::ModifierType::ALT_MASK);
            let forward = match key {
                gdk4::Key::Back => Some(false),
                gdk4::Key::Forward => Some(true),
                gdk4::Key::Left if alt => Some(false),
                gdk4::Key::Right if alt => Some(true),
                _ => None,
            };
            if is_main_window && let Some(forward) = forward {
                step_through_history(&state, &window, forward);
                return glib::Propagation::Stop;
            }
            if crate::ui::play_key::is_typing(&target) {
                return glib::Propagation::Proceed;
            }
            let pressed =
                |lower, upper| matches_shortcut_key(&target, key, keycode, modifier, lower, upper);
            let shift = modifier.contains(gdk4::ModifierType::SHIFT_MASK);

            if shift && pressed(gdk4::Key::n, gdk4::Key::N) {
                playback::skip(&state, &window, true);
                return glib::Propagation::Stop;
            }
            if shift && pressed(gdk4::Key::p, gdk4::Key::P) {
                playback::skip(&state, &window, false);
                return glib::Propagation::Stop;
            }
            if is_main_window && pressed(gdk4::Key::b, gdk4::Key::B) {
                if let Some((track, pos)) = active_bookmark_target(&state, &window) {
                    let dur = track.duration;
                    *state.pending_bookmark_track.borrow_mut() = Some(track);
                    window.player_bar().prompt_add_bookmark(pos, dur);
                }
                return glib::Propagation::Stop;
            }
            if pressed(gdk4::Key::m, gdk4::Key::M) {
                window.player_bar().toggle_mute();
                return glib::Propagation::Stop;
            }

            match key {
                // Even when a button is focused, which would otherwise be pressed (Enter does that)
                gdk4::Key::space => playback::toggle_play_pause(&state, &window),
                gdk4::Key::Left | gdk4::Key::Right => {
                    if state.audio.is_loaded() && state.pending_resume_pos.borrow().is_none() {
                        let offset = if key == gdk4::Key::Left { -5000 } else { 5000 };
                        playback::seek_by(&state, &window, offset);
                    }
                }
                gdk4::Key::Escape if is_main_window && window.close_cover() => {}
                gdk4::Key::Up => window.player_bar().adjust_volume(0.05),
                gdk4::Key::Down => window.player_bar().adjust_volume(-0.05),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        target.add_controller(controller);
    }

    fn setup_mpris(&self, mut cmd_rx: UnboundedReceiver<MprisCommand>) {
        let cmd_tx = self.state.commands.clone();
        let mpris_holder = Rc::clone(&self.state.mpris);
        let audio_clone = Arc::clone(&self.state.audio);
        let state_clone = Rc::clone(&self.state);
        let app_win = Rc::clone(&self.window);

        // Spawn MPRIS listener on local async context
        let state_mpris_init = Rc::clone(&self.state);
        glib::spawn_future_local(async move {
            match MprisService::start(cmd_tx).await {
                Ok(service) => {
                    let restored = state_mpris_init.current_track.borrow().clone();
                    if let Some(ref track) = restored {
                        let pos = state_mpris_init.pending_resume_pos.borrow().unwrap_or(0);
                        service.handler.set_position_micros(pos * 1000);
                        service.update_metadata(Some(track)).await;
                        service
                            .update_status(crate::mpris::PlaybackStatus::Paused)
                            .await;
                        service.emit_seeked(pos * 1000).await;
                    }

                    let (shuf, repeat) = {
                        let q_arc = state_mpris_init.audio.get_queue();
                        let q = q_arc.lock().unwrap();
                        (q.shuffle, q.repeat_mode)
                    };
                    let loop_st = match repeat {
                        crate::audio::types::RepeatMode::Off => crate::mpris::LoopStatus::None,
                        crate::audio::types::RepeatMode::One => crate::mpris::LoopStatus::Track,
                        crate::audio::types::RepeatMode::All => crate::mpris::LoopStatus::Playlist,
                    };
                    service.update_shuffle(shuf).await;
                    service.update_loop_status(loop_st).await;

                    *mpris_holder.borrow_mut() = Some(Rc::new(service));
                }
                Err(e) => {
                    warn!("MPRIS server start failed: {}", e);
                }
            }
        });

        // Handle MPRIS / Windows SMTC incoming commands from D-Bus / media keys
        glib::spawn_future_local(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                match cmd {
                    MprisCommand::Raise => app_win.reveal(),
                    MprisCommand::Quit => shut_down(&state_clone, &app_win),
                    MprisCommand::Play => playback::play(&state_clone, &app_win),
                    MprisCommand::PlayPause => {
                        playback::toggle_play_pause(&state_clone, &app_win);
                    }
                    MprisCommand::Pause => playback::pause(&state_clone, &app_win),
                    MprisCommand::Next => playback::skip(&state_clone, &app_win, true),
                    MprisCommand::Previous => playback::skip(&state_clone, &app_win, false),
                    MprisCommand::Stop => {
                        audio_clone.stop();
                        app_win.player_bar().update_playback_state(false);
                        app_win.mini_player().update_playback_state(false);
                        state_clone.discord.clear();
                        let mpris_holder = Rc::clone(&state_clone.mpris);
                        glib::spawn_future_local(async move {
                            if let Some(m) = mpris_service(&mpris_holder) {
                                m.update_status(crate::mpris::PlaybackStatus::Stopped).await;
                            }
                        });
                    }
                    MprisCommand::Seek(offset_ms) => {
                        playback::seek_by(&state_clone, &app_win, offset_ms);
                    }
                    MprisCommand::SetPosition(target_ms) => {
                        playback::seek_to(&state_clone, &app_win, target_ms);
                    }
                    MprisCommand::SetShuffle(shuffle) => {
                        let q_arc = audio_clone.get_queue();
                        let mut q = q_arc.lock().unwrap();
                        q.set_shuffle(shuffle);
                        drop(q);
                        let _ = state_clone.db.set_bool_setting("playback_shuffle", shuffle);
                        app_win
                            .library_view
                            .playlist_view
                            .set_shuffle_active(shuffle);
                        app_win.player_bar().set_shuffle(shuffle);
                        playback::refresh_queue(&state_clone, &app_win);
                        let mpris_holder = Rc::clone(&state_clone.mpris);
                        glib::spawn_future_local(async move {
                            if let Some(m) = mpris_service(&mpris_holder) {
                                m.update_shuffle(shuffle).await;
                            }
                        });
                    }
                    MprisCommand::SetLoopStatus(loop_status) => {
                        let mode = match loop_status {
                            crate::mpris::LoopStatus::None => crate::audio::types::RepeatMode::Off,
                            crate::mpris::LoopStatus::Track => crate::audio::types::RepeatMode::One,
                            crate::mpris::LoopStatus::Playlist => {
                                crate::audio::types::RepeatMode::All
                            }
                        };
                        audio_clone.get_queue().lock().unwrap().repeat_mode = mode;
                        let _ = state_clone
                            .db
                            .set_setting("playback_repeat", repeat_mode_to_str(mode));
                        app_win.player_bar().set_repeat_mode(mode);
                        let mpris_holder = Rc::clone(&state_clone.mpris);
                        glib::spawn_future_local(async move {
                            if let Some(m) = mpris_service(&mpris_holder) {
                                m.update_loop_status(loop_status).await;
                            }
                        });
                    }
                    MprisCommand::SetVolume(vol) => {
                        let clamped = vol.clamp(0.0, 1.0);
                        audio_clone.set_volume(clamped);
                        app_win.player_bar().set_volume(clamped);
                        let _ = state_clone
                            .db
                            .set_setting("playback_volume", &format!("{:.3}", clamped));
                    }
                }
            }
        });
    }

    fn setup_playback_sync(&self) {
        let audio_c = Arc::clone(&self.state.audio);
        let win_c = Rc::clone(&self.window);
        let state_sync = Rc::clone(&self.state);
        let sync_tick = Cell::new(0u64);

        // Smooth UI timer for waveform progress and time display (80ms interval, avoids GPU bus overload)
        glib::timeout_add_local(Duration::from_millis(80), move || {
            let state = audio_c.get_state();
            let is_playing = state == crate::audio::PlaybackState::Playing;

            if is_playing {
                let pos = audio_c.get_position_ms();
                let dur = audio_c.get_duration_ms();
                let track_id = state_sync.current_track.borrow().as_ref().map(|t| t.id);
                playback::show_position(&win_c, track_id, pos, dur);
                if pos > 0 {
                    state_sync.last_position.set(pos);
                    playback::prepare_next(&state_sync, pos, dur);
                }

                if let Some(m) = mpris_service(&state_sync.mpris) {
                    m.handler.set_position_micros(pos * 1000);
                }

                // Auto-save playback state every ~5 seconds (60 ticks * 80ms = 4.8s)
                sync_tick.set(sync_tick.get() + 1);
                if sync_tick.get().is_multiple_of(60) && pos > 0 {
                    playback::save_position(&state_sync);
                }
            }

            let bar = win_c.player_bar();
            match state_sync.sleep_timer.tick(std::time::Instant::now()) {
                SleepTick::Idle => {}
                SleepTick::AtTrackEnd => bar.update_sleep_timer_status(None, true),
                SleepTick::Running {
                    remaining_secs,
                    volume,
                } => {
                    bar.update_sleep_timer_status(Some(remaining_secs), false);
                    if let Some(volume) = volume {
                        audio_c.set_volume(volume);
                    }
                }
                SleepTick::Expired { restore_volume } => {
                    playback::pause(&state_sync, &win_c);
                    audio_c.set_volume(restore_volume);
                    bar.update_sleep_timer_status(None, false);
                }
            }

            glib::ControlFlow::Continue
        });
    }

    fn setup_audio_events(&self) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<crate::audio::AudioEvent>();
        self.state.audio.set_callback(Arc::new(move |evt| {
            let _ = tx.send(evt);
        }));

        let state_c = Rc::clone(&self.state);
        let win_c = Rc::clone(&self.window);

        glib::spawn_future_local(async move {
            while let Some(evt) = rx.recv().await {
                match evt {
                    crate::audio::AudioEvent::TrackEnded => {
                        // The user already picked another track: don't skip past it
                        if state_c.loading_track.get() {
                            continue;
                        }
                        if let Some(ref track) = *state_c.current_track.borrow() {
                            let _ = state_c.db.forget_track_position(track.id);
                        }
                        if state_c.sleep_timer.take_track_end() {
                            win_c.player_bar().update_sleep_timer_status(None, false);
                            continue;
                        }
                        playback::advance_queue(&state_c, &win_c).await;
                    }
                    crate::audio::AudioEvent::Error(reason) => {
                        playback::handle_playback_failure(&state_c, &win_c, &reason);
                    }
                    crate::audio::AudioEvent::StateChanged(_) => {
                        if state_c.loading_track.get() {
                            continue;
                        }
                        // Events queue up while a track loads, so trust the engine, not the event
                        let st = state_c.audio.get_state();
                        let is_playing = st == crate::audio::PlaybackState::Playing;
                        playback::show_playing(&state_c, &win_c, is_playing);
                        let pos = playback::effective_position_ms(&state_c);
                        if st == crate::audio::PlaybackState::Stopped {
                            state_c.discord.clear();
                        } else {
                            state_c.discord.update(
                                state_c.current_track.borrow().clone(),
                                is_playing,
                                pos,
                            );
                        }
                        if let Some(m) = mpris_service(&state_c.mpris) {
                            m.handler.set_position_micros(pos * 1000);
                            let status = if is_playing {
                                crate::mpris::PlaybackStatus::Playing
                            } else if st == crate::audio::PlaybackState::Paused {
                                crate::mpris::PlaybackStatus::Paused
                            } else {
                                crate::mpris::PlaybackStatus::Stopped
                            };
                            m.update_status(status).await;
                        }
                    }
                    _ => {}
                }
            }
        });
    }

    fn wire_player_bar(&self) {
        let player_bar = self.window.player_bar();
        let audio_c = Arc::clone(&self.state.audio);
        let win_c = Rc::clone(&self.window);
        let state_c = Rc::clone(&self.state);

        let w = Rc::clone(&win_c);
        player_bar.connect_cover_clicked(move || w.toggle_cover());

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        player_bar.connect_title_clicked(move |track| show_track_detail_internal(&s, &w, track));

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        crate::ui::artist_link::set_opener(move |user_id| {
            if w.is_mini_player.get() {
                w.toggle_mini_player();
            }
            show_artist_profile_internal(&s, &w, user_id);
        });

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        crate::ui::play_key::set_handler(move || playback::toggle_play_pause(&s, &w));

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        player_bar.connect_play_pause(move || playback::toggle_play_pause(&s, &w));

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        player_bar.connect_seek(move |pct| playback::seek_to_fraction(&s, &w, pct));

        // Volume control
        let audio_vol = Arc::clone(&audio_c);
        let state_vol = Rc::clone(&state_c);
        let mpris_vol = Rc::clone(&self.state.mpris);
        let db_vol = self.state.db.clone();
        let latest_change = Rc::new(LatestRequest::default());
        player_bar.connect_volume(move |vol| {
            audio_vol.set_volume(vol);
            state_vol.sleep_timer.user_changed_volume(vol);
            // A drag emits dozens of changes: store the value once it settles
            let change = latest_change.begin();
            let (latest, db) = (Rc::clone(&latest_change), db_vol.clone());
            glib::timeout_add_local_once(Duration::from_millis(400), move || {
                if latest.is_latest(change) {
                    save_volume(&db, vol);
                }
            });
            if let Some(m) = mpris_service(&mpris_vol) {
                m.handler.set_volume(vol);
            }
        });

        // Next / Previous (Next skips past RepeatMode::One when explicitly triggered by user)
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        player_bar.connect_next(move || playback::skip(&s, &w, true));

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        player_bar.connect_prev(move || playback::skip(&s, &w, false));

        // Shuffle
        let audio_shuf = Arc::clone(&audio_c);
        let win_shuf = Rc::clone(&win_c);
        let state_shuf = Rc::clone(&state_c);
        player_bar.connect_shuffle(move || {
            let q_arc = audio_shuf.get_queue();
            let mut q = q_arc.lock().unwrap();
            let active = q.toggle_shuffle();
            drop(q);
            let _ = state_shuf.db.set_bool_setting("playback_shuffle", active);
            win_shuf
                .library_view
                .playlist_view
                .set_shuffle_active(active);
            win_shuf.player_bar().set_shuffle(active);
            playback::refresh_queue(&state_shuf, &win_shuf);
            let m_c = Rc::clone(&state_shuf.mpris);
            glib::spawn_future_local(async move {
                if let Some(m) = mpris_service(&m_c) {
                    m.update_shuffle(active).await;
                }
            });
            active
        });

        // Repeat
        let audio_rep = Arc::clone(&audio_c);
        let win_rep = Rc::clone(&win_c);
        let state_rep = Rc::clone(&state_c);
        player_bar.connect_repeat(move || {
            let new_mode = audio_rep.get_queue().lock().unwrap().cycle_repeat();
            let _ = state_rep
                .db
                .set_setting("playback_repeat", repeat_mode_to_str(new_mode));
            win_rep.player_bar().set_repeat_mode(new_mode);
            let m_c = Rc::clone(&state_rep.mpris);
            glib::spawn_future_local(async move {
                if let Some(m) = mpris_service(&m_c) {
                    let loop_st = match new_mode {
                        crate::audio::types::RepeatMode::Off => crate::mpris::LoopStatus::None,
                        crate::audio::types::RepeatMode::One => crate::mpris::LoopStatus::Track,
                        crate::audio::types::RepeatMode::All => crate::mpris::LoopStatus::Playlist,
                    };
                    m.update_loop_status(loop_st).await;
                }
            });
            new_mode
        });

        // Like / Unlike from player bar
        let state_like = Rc::clone(&state_c);
        let win_like = Rc::clone(&win_c);
        player_bar.connect_like(move |liked| {
            let track_opt = state_like.current_track.borrow().clone();
            if let Some(track) = track_opt {
                handle_track_like_internal(&state_like, &win_like, track, liked);
            }
        });

        // Mini player toggle
        let win_mini = Rc::clone(&win_c);
        player_bar.connect_toggle_mini(move || {
            win_mini.toggle_mini_player();
        });

        // Queue jump
        let audio_q_jump = Arc::clone(&audio_c);
        let state_q_jump = Rc::clone(&state_c);
        let win_q_jump = Rc::clone(&win_c);
        player_bar.connect_queue_jump(move |idx| {
            let track_opt = audio_q_jump.get_queue().lock().unwrap().jump_to(idx);
            if let Some(t) = track_opt {
                spawn_play(&state_q_jump, &win_q_jump, t, 0);
            }
        });

        // Queue remove
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        player_bar.connect_queue_remove(move |idx| {
            s.audio.get_queue().lock().unwrap().remove_at(idx);
            playback::refresh_queue(&s, &w);
        });

        // Queue reorder
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        player_bar.connect_queue_move(move |from, to| {
            s.audio.get_queue().lock().unwrap().move_item(from, to);
            playback::refresh_queue(&s, &w);
        });

        // Queue clear
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        player_bar.connect_queue_clear(move || {
            s.audio.get_queue().lock().unwrap().clear();
            playback::refresh_queue(&s, &w);
        });

        // Pitch-Preserving Speed Control (0.5x - 2.5x)
        let audio_spd = Arc::clone(&audio_c);
        player_bar.connect_speed(move |spd| {
            audio_spd.set_speed(spd);
        });

        // Smart Sleep Timer
        let state_sl = Rc::clone(&state_c);
        let win_sl = Rc::clone(&win_c);
        player_bar.connect_sleep_timer(move |secs_opt, end_of_track| {
            let timer = &state_sl.sleep_timer;
            let restore_volume = if end_of_track {
                timer.start_at_track_end()
            } else if let Some(secs) = secs_opt {
                timer.start(
                    std::time::Instant::now(),
                    Duration::from_secs(secs as u64),
                    state_sl.audio.get_volume(),
                )
            } else {
                timer.cancel()
            };
            if let Some(volume) = restore_volume {
                state_sl.audio.set_volume(volume);
            }
            win_sl
                .player_bar()
                .update_sleep_timer_status(secs_opt.map(u64::from), end_of_track);
        });

        // Quick Bookmark from Player Bar
        let state_bm_pb = Rc::clone(&state_c);
        let win_bm_pb = Rc::clone(&win_c);
        player_bar.connect_add_bookmark(move || {
            if let Some((track, pos)) = active_bookmark_target(&state_bm_pb, &win_bm_pb) {
                let dur = track.duration;
                *state_bm_pb.pending_bookmark_track.borrow_mut() = Some(track);
                win_bm_pb.player_bar().prompt_add_bookmark(pos, dur);
            }
        });

        // Save Bookmark from Naming Prompt
        let state_bm_save = Rc::clone(&state_c);
        let win_bm_save = Rc::clone(&win_c);
        player_bar.connect_save_bookmark(move |pos_ms, note| {
            let target_track = state_bm_save
                .pending_bookmark_track
                .borrow_mut()
                .take()
                .or_else(|| state_bm_save.current_track.borrow().clone());
            if let Some(track) = target_track {
                let clean_note = if note.trim().is_empty() {
                    "Bookmark".to_string()
                } else {
                    note.trim().to_string()
                };
                let _ = state_bm_save.db.add_bookmark(track.id, pos_ms, &clean_note);
                refresh_bookmarks_ui(&state_bm_save, &win_bm_save, track.id, track.duration);
            }
        });

        // Stash Toggle from Player Bar
        let state_st_pb = Rc::clone(&state_c);
        let win_st_pb = Rc::clone(&win_c);
        player_bar.connect_stash(move || {
            let track_opt = state_st_pb.current_track.borrow().clone();
            if let Some(track) = track_opt {
                handle_toggle_stash_internal(&state_st_pb, &win_st_pb, track);
            }
        });

        // Add to Playlist from Player Bar More menu
        let state_add_pl_pb = Rc::clone(&state_c);
        let win_add_pl_pb = Rc::clone(&win_c);
        player_bar.connect_add_to_playlist(move |track| {
            handle_add_to_playlist_internal(&state_add_pl_pb, &win_add_pl_pb, track);
        });

        // Wire Mini Player controls
        let mini = self.window.mini_player();

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        mini.connect_play_pause(move || playback::toggle_play_pause(&s, &w));
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        mini.connect_next(move || playback::skip(&s, &w, true));
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        mini.connect_prev(move || playback::skip(&s, &w, false));
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        mini.connect_seek(move |pct| playback::seek_to_fraction(&s, &w, pct));

        // Mini Like
        let state_mini_like = Rc::clone(&state_c);
        let win_mini_like = Rc::clone(&win_c);
        mini.connect_like(move |liked| {
            let track_opt = state_mini_like.current_track.borrow().clone();
            if let Some(track) = track_opt {
                handle_track_like_internal(&state_mini_like, &win_mini_like, track, liked);
            }
        });

        // Mini Restore
        let win_mini_restore = Rc::clone(&win_c);
        mini.connect_restore(move || {
            win_mini_restore.toggle_mini_player();
        });
    }

    fn wire_views(&self) {
        let state_c = Rc::clone(&self.state);
        let win_c = Rc::clone(&self.window);

        self.window.library_view.enable_filter();
        self.window.library_view.playlist_view.enable_filter();

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window
            .library_view
            .playlist_view
            .connect_reorder(move |id, tracks| save_playlist_order(&s, &w, id, tracks));

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window
            .library_view
            .playlist_view
            .connect_download(move |playlist| toggle_playlist_download(&s, &w, playlist));

        let w = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_cover_clicked(move |url| w.open_cover(&url));

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window
            .search_view
            .connect_load_more(move |page, query, filter| {
                let (s, w) = (Rc::clone(&s), Rc::clone(&w));
                glib::spawn_future_local(async move {
                    load_more_results(&s, &w, page, query, filter).await;
                });
            });

        let db = self.state.db.clone();
        self.window
            .search_view
            .connect_recent_changed(move |recent| {
                if let Ok(json) = serde_json::to_string(recent) {
                    let _ = db.set_setting("recent_searches", &json);
                }
            });

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window
            .artist_profile_view
            .connect_load_more(move |artist, page| {
                let (s, w) = (Rc::clone(&s), Rc::clone(&w));
                glib::spawn_future_local(async move {
                    load_more_artist_tracks(&s, &w, artist, page).await;
                });
            });

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window.connect_view_changed(move |view_name| {
            if view_name == "search" && !w.search_view.is_explore_loaded() {
                let (s, w) = (Rc::clone(&s), Rc::clone(&w));
                glib::spawn_future_local(async move {
                    load_search_explore_internal(&s, &w).await;
                });
            }
        });

        // The sidebar always leads to the start of a page, whatever is open there
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window.connect_navigate(move |target| {
            use crate::ui::sidebar::NavTarget;
            let place = match target {
                NavTarget::Discover => Place::Discover(w.stream_view.first_genre()),
                NavTarget::Search => Place::empty_search(),
                NavTarget::Library => {
                    w.library_view.reset_filter();
                    Place::Library(crate::ui::views::LibraryTab::Likes)
                }
                NavTarget::Upload => Place::Upload,
                NavTarget::Settings => Place::Settings,
                NavTarget::Notifications | NavTarget::Messages => return,
            };
            go_to(&s, &w, place);
            w.scroll_to_top();
        });

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window
            .connect_side_buttons(move |forward| step_through_history(&s, &w, forward));

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window.library_view.connect_tab_clicked(move |tab| {
            go_to(&s, &w, Place::Library(tab));
            w.scroll_to_top();
        });

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window
            .library_view
            .playlist_view
            .connect_closed(move || {
                let all = Place::Library(crate::ui::views::LibraryTab::Playlists);
                go_to(&s, &w, all);
            });

        // 1. Stream / Discover View
        let s_stm_q_play = Rc::clone(&state_c);
        let w_stm_q_play = Rc::clone(&win_c);
        self.window
            .stream_view
            .connect_play_queue(move |tracks, idx| {
                handle_play_queue_internal(&s_stm_q_play, &w_stm_q_play, tracks, idx);
            });

        let s1 = Rc::clone(&state_c);
        let w1 = Rc::clone(&win_c);
        self.window.stream_view.connect_play_track(move |track| {
            spawn_play(&s1, &w1, track, 0);
        });

        let s_stm_like = Rc::clone(&state_c);
        let w_stm_like = Rc::clone(&win_c);
        self.window
            .stream_view
            .connect_like_track(move |track, liked| {
                handle_track_like_internal(&s_stm_like, &w_stm_like, track, liked);
            });

        let s_sel = Rc::clone(&state_c);
        let w_sel = Rc::clone(&win_c);
        self.window.stream_view.connect_select_track(move |track| {
            show_track_detail_internal(&s_sel, &w_sel, track);
        });

        let s_stm_up_next = Rc::clone(&state_c);
        let w_stm_up_next = Rc::clone(&win_c);
        self.window
            .stream_view
            .connect_queue_track(move |track, place| {
                handle_add_to_up_next(&s_stm_up_next, &w_stm_up_next, track, place);
            });

        let s_stm_art = Rc::clone(&state_c);
        let w_stm_art = Rc::clone(&win_c);
        self.window
            .stream_view
            .connect_artist_click(move |user_id| {
                show_artist_profile_internal(&s_stm_art, &w_stm_art, user_id);
            });

        let s_stm_stash = Rc::clone(&state_c);
        let w_stm_stash = Rc::clone(&win_c);
        self.window.stream_view.connect_stash_track(move |track| {
            handle_toggle_stash_internal(&s_stm_stash, &w_stm_stash, track);
        });
        let s_stm_chk = Rc::clone(&state_c);
        self.window
            .stream_view
            .set_stash_checker(move |track_id| s_stm_chk.db.is_track_stashed(track_id));

        let s_stm_add_pl = Rc::clone(&state_c);
        let w_stm_add_pl = Rc::clone(&win_c);
        self.window
            .stream_view
            .connect_add_to_playlist(move |track| {
                handle_add_to_playlist_internal(&s_stm_add_pl, &w_stm_add_pl, track);
            });

        let s_stm_ref = Rc::clone(&state_c);
        let w_stm_ref = Rc::clone(&win_c);
        self.window.stream_view.connect_refresh(move |genre| {
            let s = Rc::clone(&s_stm_ref);
            let w = Rc::clone(&w_stm_ref);
            glib::spawn_future_local(async move {
                refresh_stream_view(&s, &w, &genre).await;
            });
        });

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window
            .stream_view
            .connect_open_settings(move || go_to(&s, &w, Place::Settings));

        let s_genre = Rc::clone(&state_c);
        let w_genre = Rc::clone(&win_c);
        self.window.stream_view.connect_genre_change(move |genre| {
            let s = Rc::clone(&s_genre);
            let w = Rc::clone(&w_genre);
            s.history.borrow_mut().visit(Place::Discover(genre.clone()));
            w.stream_view.show_skeleton();
            glib::spawn_future_local(async move {
                refresh_stream_view(&s, &w, &genre).await;
            });
        });

        // 2. Search View
        let s_search = Rc::clone(&state_c);
        let w_search = Rc::clone(&win_c);
        self.window
            .search_view
            .connect_search(move |query, filter| {
                let s = Rc::clone(&s_search);
                let w = Rc::clone(&w_search);
                // A search can also start just after the user left the page
                if w.is_view_shown("search") {
                    s.history.borrow_mut().visit(Place::Search {
                        query: query.clone(),
                        filter,
                    });
                }
                if query.trim().is_empty() {
                    w.search_view.render_explore();
                    if !w.search_view.is_explore_loaded() {
                        glib::spawn_future_local(async move {
                            load_search_explore_internal(&s, &w).await;
                        });
                    }
                    return;
                }
                if crate::url_handler::is_soundcloud_url(&query) {
                    open_soundcloud_url_internal(&s, &w, &query);
                    return;
                }
                glib::spawn_future_local(async move {
                    w.search_view.show_skeleton_if_exploring();
                    w.search_view.set_loading(true);
                    match s.client.search(&query, filter, 30).await {
                        Ok(mut results) => {
                            let liked_ids = s.db.get_liked_track_ids();
                            for item in &mut results.collection {
                                if let crate::models::search::SearchResultItem::Track(t) = item
                                    && liked_ids.contains(&t.id)
                                {
                                    t.user_favorite = Some(true);
                                }
                            }
                            if w.search_view.current_query() == query
                                && w.search_view.current_filter() == filter
                            {
                                w.search_view.set_results(results);
                            }
                        }
                        Err(e) => {
                            warn!("Search failed: {:#}", e);
                            if w.search_view.current_query() == query
                                && w.search_view.current_filter() == filter
                            {
                                w.search_view.set_error();
                            }
                        }
                    }
                    w.search_view.set_loading(false);
                });
            });

        let s_srch_q = Rc::clone(&state_c);
        let w_srch_q = Rc::clone(&win_c);
        self.window
            .search_view
            .connect_play_queue(move |tracks, idx| {
                handle_play_queue_internal(&s_srch_q, &w_srch_q, tracks, idx);
            });

        let s_srch_play = Rc::clone(&state_c);
        let w_srch_play = Rc::clone(&win_c);
        self.window.search_view.connect_play_track(move |track| {
            spawn_play(&s_srch_play, &w_srch_play, track, 0);
        });

        let s_srch_like = Rc::clone(&state_c);
        let w_srch_like = Rc::clone(&win_c);
        self.window
            .search_view
            .connect_like_track(move |track, liked| {
                handle_track_like_internal(&s_srch_like, &w_srch_like, track, liked);
            });

        let s_srch_sel = Rc::clone(&state_c);
        let w_srch_sel = Rc::clone(&win_c);
        self.window.search_view.connect_select_track(move |track| {
            show_track_detail_internal(&s_srch_sel, &w_srch_sel, track);
        });

        let s_srch_usr = Rc::clone(&state_c);
        let w_srch_usr = Rc::clone(&win_c);
        self.window.search_view.connect_select_user(move |user_id| {
            show_artist_profile_internal(&s_srch_usr, &w_srch_usr, user_id);
        });

        let s_srch_up_next = Rc::clone(&state_c);
        let w_srch_up_next = Rc::clone(&win_c);
        self.window
            .search_view
            .connect_queue_track(move |track, place| {
                handle_add_to_up_next(&s_srch_up_next, &w_srch_up_next, track, place);
            });

        let s_srch_stash = Rc::clone(&state_c);
        let w_srch_stash = Rc::clone(&win_c);
        self.window.search_view.connect_stash_track(move |track| {
            handle_toggle_stash_internal(&s_srch_stash, &w_srch_stash, track);
        });
        let s_srch_chk = Rc::clone(&state_c);
        self.window
            .search_view
            .set_stash_checker(move |track_id| s_srch_chk.db.is_track_stashed(track_id));

        let s_srch_add_pl = Rc::clone(&state_c);
        let w_srch_add_pl = Rc::clone(&win_c);
        self.window
            .search_view
            .connect_add_to_playlist(move |track| {
                handle_add_to_playlist_internal(&s_srch_add_pl, &w_srch_add_pl, track);
            });

        let s_srch_pl = Rc::clone(&state_c);
        let w_srch_pl = Rc::clone(&win_c);
        self.window
            .search_view
            .connect_select_playlist(move |pl_id| {
                open_playlist(&s_srch_pl, &w_srch_pl, pl_id);
            });

        // 2b. Artist Profile View
        let s_art_q = Rc::clone(&state_c);
        let w_art_q = Rc::clone(&win_c);
        self.window
            .artist_profile_view
            .connect_play_queue(move |tracks, idx| {
                handle_play_queue_internal(&s_art_q, &w_art_q, tracks, idx);
            });

        let s_art_play = Rc::clone(&state_c);
        let w_art_play = Rc::clone(&win_c);
        self.window
            .artist_profile_view
            .connect_play_track(move |track| {
                spawn_play(&s_art_play, &w_art_play, track, 0);
            });

        let s_art_all = Rc::clone(&state_c);
        let w_art_all = Rc::clone(&win_c);
        self.window
            .artist_profile_view
            .connect_play_all(move |tracks| {
                handle_play_queue_internal(&s_art_all, &w_art_all, tracks, 0);
            });

        let s_art_like = Rc::clone(&state_c);
        let w_art_like = Rc::clone(&win_c);
        self.window
            .artist_profile_view
            .connect_like_track(move |track, liked| {
                handle_track_like_internal(&s_art_like, &w_art_like, track, liked);
            });

        let s_art_sel = Rc::clone(&state_c);
        let w_art_sel = Rc::clone(&win_c);
        self.window
            .artist_profile_view
            .connect_select_track(move |track| {
                show_track_detail_internal(&s_art_sel, &w_art_sel, track);
            });

        let s_art_fol = Rc::clone(&state_c);
        let w_art_fol = Rc::clone(&win_c);
        self.window
            .artist_profile_view
            .connect_toggle_follow(move |uid, follow| {
                let s = Rc::clone(&s_art_fol);
                let w = Rc::clone(&w_art_fol);
                glib::spawn_future_local(async move {
                    let Err(e) = s.client.follow_user(uid, follow).await else {
                        return;
                    };
                    warn!("Follow request for {} failed: {:#}", uid, e);
                    if w.artist_profile_view.current_artist_id() == Some(uid) {
                        w.artist_profile_view.set_following(!follow);
                    }
                    w.show_toast(if s.client.session.is_authenticated().await {
                        "SoundCloud didn't accept the change. Try again later."
                    } else {
                        "Sign in from Settings to follow artists"
                    });
                });
            });

        let s_art_up_next = Rc::clone(&state_c);
        let w_art_up_next = Rc::clone(&win_c);
        self.window
            .artist_profile_view
            .connect_queue_track(move |track, place| {
                handle_add_to_up_next(&s_art_up_next, &w_art_up_next, track, place);
            });

        let s_art_stash = Rc::clone(&state_c);
        let w_art_stash = Rc::clone(&win_c);
        self.window
            .artist_profile_view
            .connect_stash_track(move |track| {
                handle_toggle_stash_internal(&s_art_stash, &w_art_stash, track);
            });
        let s_art_chk = Rc::clone(&state_c);
        self.window
            .artist_profile_view
            .set_stash_checker(move |track_id| s_art_chk.db.is_track_stashed(track_id));

        let s_art_add_pl = Rc::clone(&state_c);
        let w_art_add_pl = Rc::clone(&win_c);
        self.window
            .artist_profile_view
            .connect_add_to_playlist(move |track| {
                handle_add_to_playlist_internal(&s_art_add_pl, &w_art_add_pl, track);
            });

        // 3. Library View
        let s_lib_q = Rc::clone(&state_c);
        let w_lib_q = Rc::clone(&win_c);
        self.window
            .library_view
            .connect_play_queue(move |tracks, idx| {
                handle_play_queue_internal(&s_lib_q, &w_lib_q, tracks, idx);
            });

        let s_lib_play = Rc::clone(&state_c);
        let w_lib_play = Rc::clone(&win_c);
        self.window.library_view.connect_play_track(move |track| {
            spawn_play(&s_lib_play, &w_lib_play, track, 0);
        });

        let s_lib_like = Rc::clone(&state_c);
        let w_lib_like = Rc::clone(&win_c);
        self.window
            .library_view
            .connect_like_track(move |track, liked| {
                handle_track_like_internal(&s_lib_like, &w_lib_like, track, liked);
            });

        let s_lib_sel = Rc::clone(&state_c);
        let w_lib_sel = Rc::clone(&win_c);
        self.window.library_view.connect_select_track(move |track| {
            show_track_detail_internal(&s_lib_sel, &w_lib_sel, track);
        });

        let s_lib_art = Rc::clone(&state_c);
        let w_lib_art = Rc::clone(&win_c);
        self.window
            .library_view
            .connect_artist_click(move |user_id| {
                show_artist_profile_internal(&s_lib_art, &w_lib_art, user_id);
            });

        let s_lib_tab = Rc::clone(&state_c);
        let w_lib_tab = Rc::clone(&win_c);
        self.window
            .library_view
            .connect_tab_change(move |tab| match tab {
                crate::ui::views::LibraryTab::Likes => {
                    if let Ok(tracks) = s_lib_tab.db.get_liked_tracks() {
                        w_lib_tab.library_view.set_tracks(tracks);
                    }
                    let s = Rc::clone(&s_lib_tab);
                    let w = Rc::clone(&w_lib_tab);
                    glib::spawn_future_local(async move {
                        if s.client.session.is_authenticated().await {
                            refresh_likes_live(&s, &w).await;
                        }
                    });
                }
                crate::ui::views::LibraryTab::Playlists => {
                    if let Ok(cached_pls) = s_lib_tab.db.get_cached_playlists() {
                        w_lib_tab.library_view.set_playlists(cached_pls);
                    }
                    let s = Rc::clone(&s_lib_tab);
                    let w = Rc::clone(&w_lib_tab);
                    glib::spawn_future_local(async move {
                        if s.client.session.is_authenticated().await {
                            refresh_playlists_live(&s, &w).await;
                        }
                    });
                }
                crate::ui::views::LibraryTab::History => {
                    if let Ok(mut tracks) = s_lib_tab.db.get_playback_history(50) {
                        stamp_liked_tracks(&s_lib_tab.db, &mut tracks);
                        w_lib_tab.library_view.set_tracks(tracks);
                    }
                }
                crate::ui::views::LibraryTab::Stash => {
                    if let Ok(stashed) = s_lib_tab.db.get_stashed_tracks() {
                        w_lib_tab.library_view.set_stashed_tracks(stashed);
                    }
                }
            });

        let s_lib_ref = Rc::clone(&state_c);
        let w_lib_ref = Rc::clone(&win_c);
        self.window.library_view.connect_refresh(move |tab| {
            let s = Rc::clone(&s_lib_ref);
            let w = Rc::clone(&w_lib_ref);
            glib::spawn_future_local(async move {
                match tab {
                    crate::ui::views::LibraryTab::Likes => {
                        if s.client.session.is_authenticated().await {
                            refresh_likes_live(&s, &w).await;
                        } else if let Ok(tracks) = s.db.get_liked_tracks() {
                            w.library_view.set_tracks(tracks);
                        }
                    }
                    crate::ui::views::LibraryTab::Playlists => {
                        if s.client.session.is_authenticated().await {
                            refresh_playlists_live(&s, &w).await;
                        } else if let Ok(pls) = s.db.get_cached_playlists() {
                            w.library_view.set_playlists(pls);
                        }
                    }
                    crate::ui::views::LibraryTab::History => {
                        if let Ok(mut tracks) = s.db.get_playback_history(50) {
                            stamp_liked_tracks(&s.db, &mut tracks);
                            w.library_view.set_tracks(tracks);
                        }
                    }
                    crate::ui::views::LibraryTab::Stash => {
                        if let Ok(stashed) = s.db.get_stashed_tracks() {
                            w.library_view.set_stashed_tracks(stashed);
                        }
                    }
                }
            });
        });

        let s_lib_add_pl = Rc::clone(&state_c);
        let w_lib_add_pl = Rc::clone(&win_c);
        self.window
            .library_view
            .connect_add_to_playlist(move |track| {
                handle_add_to_playlist_internal(&s_lib_add_pl, &w_lib_add_pl, track);
            });

        let s_lib_rem_st = Rc::clone(&state_c);
        let w_lib_rem_st = Rc::clone(&win_c);
        self.window
            .library_view
            .connect_remove_stash(move |track_id| {
                remove_download(&s_lib_rem_st, &w_lib_rem_st, track_id);
            });

        let s_lib_up_next = Rc::clone(&state_c);
        let w_lib_up_next = Rc::clone(&win_c);
        self.window
            .library_view
            .connect_queue_track(move |track, place| {
                handle_add_to_up_next(&s_lib_up_next, &w_lib_up_next, track, place);
            });

        let s_lib_stash = Rc::clone(&state_c);
        let w_lib_stash = Rc::clone(&win_c);
        self.window.library_view.connect_stash_track(move |track| {
            handle_toggle_stash_internal(&s_lib_stash, &w_lib_stash, track);
        });
        let s_lib_chk = Rc::clone(&state_c);
        self.window
            .library_view
            .set_stash_checker(move |track_id| s_lib_chk.db.is_track_stashed(track_id));

        // 4. Playlist View (inside Library)
        let s_pl_q = Rc::clone(&state_c);
        let w_pl_q = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_play_queue(move |tracks, start_idx| {
                handle_play_queue_internal(&s_pl_q, &w_pl_q, tracks, start_idx);
            });

        let s_pl_play = Rc::clone(&state_c);
        let w_pl_play = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_play_track(move |track| {
                spawn_play(&s_pl_play, &w_pl_play, track, 0);
            });

        let s_pl_trk_like = Rc::clone(&state_c);
        let w_pl_trk_like = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_like_track(move |track, liked| {
                handle_track_like_internal(&s_pl_trk_like, &w_pl_trk_like, track, liked);
            });

        let s_pl_det = Rc::clone(&state_c);
        let w_pl_det = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_select_track(move |track| {
                show_track_detail_internal(&s_pl_det, &w_pl_det, track);
            });

        let s_pl_art = Rc::clone(&state_c);
        let w_pl_art = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_artist_click(move |user_id| {
                show_artist_profile_internal(&s_pl_art, &w_pl_art, user_id);
            });

        let s_pl_up_next = Rc::clone(&state_c);
        let w_pl_up_next = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_queue_track(move |track, place| {
                handle_add_to_up_next(&s_pl_up_next, &w_pl_up_next, track, place);
            });

        let s_pl_stash = Rc::clone(&state_c);
        let w_pl_stash = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_stash_track(move |track| {
                handle_toggle_stash_internal(&s_pl_stash, &w_pl_stash, track);
            });
        let s_pl_chk = Rc::clone(&state_c);
        self.window
            .library_view
            .playlist_view
            .set_stash_checker(move |track_id| s_pl_chk.db.is_track_stashed(track_id));

        let s_pl_unlike = Rc::clone(&state_c);
        let w_pl_unlike = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_unlike_playlist(move |playlist_id, is_owned| {
                let s = Rc::clone(&s_pl_unlike);
                let w = Rc::clone(&w_pl_unlike);
                s.history.borrow_mut().forget(&Place::Playlist(playlist_id));
                glib::spawn_future_local(async move {
                    let res = if is_owned {
                        s.client.delete_playlist(playlist_id).await
                    } else {
                        s.client.toggle_like_playlist(playlist_id, false).await
                    };
                    if let Err(e) = res {
                        warn!(
                            "Failed to {} playlist {}: {}",
                            if is_owned { "delete" } else { "unlike" },
                            playlist_id,
                            e
                        );
                        w.library_view.playlist_view.invalidate_list();
                        w.show_toast(if is_owned {
                            "SoundCloud didn't delete the playlist"
                        } else {
                            "SoundCloud didn't remove the playlist"
                        });
                    }
                    refresh_playlists_live(&s, &w).await;
                });
            });

        let s_pl_add_pl = Rc::clone(&state_c);
        let w_pl_add_pl = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_add_to_playlist(move |track| {
                handle_add_to_playlist_internal(&s_pl_add_pl, &w_pl_add_pl, track);
            });

        let s_pl_rem_trk = Rc::clone(&state_c);
        let w_pl_rem_trk = Rc::clone(&win_c);
        self.window.library_view.playlist_view.connect_remove_track(
            move |playlist_id, track_id| {
                let s = Rc::clone(&s_pl_rem_trk);
                let w = Rc::clone(&w_pl_rem_trk);
                glib::spawn_future_local(async move {
                    w.library_view.playlist_view.set_loading(true);
                    match s
                        .client
                        .remove_track_from_playlist(playlist_id, track_id)
                        .await
                    {
                        Ok(_) => {
                            w.show_toast("Removed track from playlist");
                            reload_playlist(&s, &w, playlist_id).await;
                            refresh_playlists_live(&s, &w).await;
                        }
                        Err(e) => {
                            warn!(
                                "Failed to remove track {} from playlist {}: {}",
                                track_id, playlist_id, e
                            );
                            w.show_toast("Could not remove track from playlist");
                            reload_playlist(&s, &w, playlist_id).await;
                        }
                    }
                    w.library_view.playlist_view.set_loading(false);
                });
            },
        );

        let s_pl_ref_det = Rc::clone(&state_c);
        let w_pl_ref_det = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_refresh_detail(move |pl_id| {
                let s = Rc::clone(&s_pl_ref_det);
                let w = Rc::clone(&w_pl_ref_det);
                glib::spawn_future_local(async move {
                    open_playlist_detail_live(&s, &w, pl_id).await;
                });
            });

        let audio_pl_shuf = Arc::clone(&self.state.audio);
        let win_pl_shuf = Rc::clone(&self.window);
        let state_pl_shuf = Rc::clone(&self.state);
        self.window
            .library_view
            .playlist_view
            .connect_shuffle_toggled(move |active| {
                let q_arc = audio_pl_shuf.get_queue();
                let mut q = q_arc.lock().unwrap();
                q.set_shuffle(active);
                drop(q);
                let _ = state_pl_shuf
                    .db
                    .set_bool_setting("playback_shuffle", active);
                win_pl_shuf.player_bar().set_shuffle(active);
                playback::refresh_queue(&state_pl_shuf, &win_pl_shuf);
                let m_c = Rc::clone(&state_pl_shuf.mpris);
                glib::spawn_future_local(async move {
                    if let Some(m) = mpris_service(&m_c) {
                        m.update_shuffle(active).await;
                    }
                });
            });

        let s_pl_sel = Rc::clone(&state_c);
        let w_pl_sel = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_select_playlist(move |pl_id| {
                open_playlist(&s_pl_sel, &w_pl_sel, pl_id);
            });

        let s_pl_create = Rc::clone(&state_c);
        let w_pl_create = Rc::clone(&win_c);
        self.window
            .library_view
            .playlist_view
            .connect_create_playlist(move |payload| {
                let s = Rc::clone(&s_pl_create);
                let w = Rc::clone(&w_pl_create);
                glib::spawn_future_local(async move {
                    match s.client.create_playlist(payload).await {
                        Ok(pl) => {
                            info!(
                                "Created playlist '{}' (ID: {}) on SoundCloud",
                                pl.title, pl.id
                            );
                            refresh_playlists_live(&s, &w).await;
                        }
                        Err(e) => {
                            warn!("Could not create playlist: {}", e);
                            w.show_toast("SoundCloud didn't create the playlist");
                        }
                    }
                });
            });

        // 5. Track Detail View
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window
            .connect_back(move || step_through_history(&s, &w, false));

        let s_td_play = Rc::clone(&state_c);
        let w_td_play = Rc::clone(&win_c);
        self.window
            .track_detail_view
            .connect_play_track(move |track| {
                let is_current =
                    s_td_play.current_track.borrow().as_ref().map(|t| t.id) == Some(track.id);
                if is_current {
                    playback::toggle_play_pause(&s_td_play, &w_td_play);
                } else {
                    spawn_play(&s_td_play, &w_td_play, track, 0);
                }
            });

        let win_td_seek = Rc::clone(&self.window);
        let state_td_seek = Rc::clone(&self.state);
        self.window.track_detail_view.connect_seek(move |pct| {
            if let Some(detail_track) = win_td_seek.track_detail_view.current_track() {
                let is_loaded = state_td_seek.current_track.borrow().as_ref().map(|t| t.id)
                    == Some(detail_track.id)
                    && state_td_seek.audio.is_loaded();
                let dur = if is_loaded {
                    state_td_seek
                        .audio
                        .get_duration_ms()
                        .max(detail_track.duration)
                } else {
                    detail_track.duration
                };
                if dur > 0 {
                    let target_ms = (pct.clamp(0.0, 1.0) * dur as f64) as u64;
                    jump_to_track_position(
                        &state_td_seek,
                        &win_td_seek,
                        detail_track,
                        target_ms,
                        false,
                    );
                }
            }
        });

        let win_td_jump = Rc::clone(&self.window);
        let state_td_jump = Rc::clone(&self.state);
        self.window
            .track_detail_view
            .connect_jump_timestamp(move |track, target_ms| {
                jump_to_track_position(&state_td_jump, &win_td_jump, track, target_ms, true);
            });

        let s_td_post = Rc::clone(&state_c);
        let w_td_post = Rc::clone(&win_c);
        self.window
            .track_detail_view
            .connect_post_comment(move |track_id, body, timestamp_ms| {
                let s = Rc::clone(&s_td_post);
                let w = Rc::clone(&w_td_post);
                glib::spawn_future_local(async move {
                    match s.client.post_comment(track_id, &body, timestamp_ms).await {
                        Ok(_) => {
                            let dur = w
                                .track_detail_view
                                .current_track()
                                .map_or(0, |t| t.duration);
                            load_comments(&s, &w, track_id, dur).await;
                        }
                        Err(e) => {
                            warn!("Failed to post comment: {:#}", e);
                            w.track_detail_view.restore_comment_text(&body);
                            w.show_toast(if s.client.session.is_authenticated().await {
                                "Your comment couldn't be posted"
                            } else {
                                "Sign in from Settings to comment"
                            });
                        }
                    }
                });
            });

        let s_td_usr = Rc::clone(&state_c);
        let w_td_usr = Rc::clone(&win_c);
        self.window
            .track_detail_view
            .connect_select_user(move |user_id| {
                show_artist_profile_internal(&s_td_usr, &w_td_usr, user_id);
            });

        // Track Detail Personal Bookmarks & Stash
        let s_td_bm = Rc::clone(&state_c);
        let w_td_bm = Rc::clone(&win_c);
        self.window
            .track_detail_view
            .connect_add_bookmark(move |track_id, timestamp_ms, note| {
                let _ = s_td_bm.db.add_bookmark(track_id, timestamp_ms, &note);
                let fallback_dur = w_td_bm
                    .track_detail_view
                    .current_track()
                    .map(|t| t.duration)
                    .unwrap_or(0);
                refresh_bookmarks_ui(&s_td_bm, &w_td_bm, track_id, fallback_dur);
            });

        let s_td_ed_bm = Rc::clone(&state_c);
        let w_td_ed_bm = Rc::clone(&win_c);
        self.window
            .track_detail_view
            .connect_edit_bookmark(move |bookmark_id, new_note| {
                let _ = s_td_ed_bm.db.update_bookmark_note(bookmark_id, &new_note);
                if let Some(track) = w_td_ed_bm
                    .track_detail_view
                    .current_track()
                    .or_else(|| s_td_ed_bm.current_track.borrow().clone())
                {
                    refresh_bookmarks_ui(&s_td_ed_bm, &w_td_ed_bm, track.id, track.duration);
                }
            });

        let s_td_del_bm = Rc::clone(&state_c);
        let w_td_del_bm = Rc::clone(&win_c);
        self.window
            .track_detail_view
            .connect_delete_bookmark(move |bookmark_id| {
                let _ = s_td_del_bm.db.delete_bookmark(bookmark_id);
                if let Some(track) = w_td_del_bm
                    .track_detail_view
                    .current_track()
                    .or_else(|| s_td_del_bm.current_track.borrow().clone())
                {
                    refresh_bookmarks_ui(&s_td_del_bm, &w_td_del_bm, track.id, track.duration);
                }
            });

        let s_td_stash = Rc::clone(&state_c);
        let w_td_stash = Rc::clone(&win_c);
        self.window.track_detail_view.connect_stash(move || {
            if let Some(track) = w_td_stash
                .track_detail_view
                .current_track()
                .or_else(|| s_td_stash.current_track.borrow().clone())
            {
                handle_toggle_stash_internal(&s_td_stash, &w_td_stash, track);
            }
        });

        let s_td_like = Rc::clone(&state_c);
        let w_td_like = Rc::clone(&win_c);
        self.window
            .track_detail_view
            .connect_like_track(move |track, liked| {
                handle_track_like_internal(&s_td_like, &w_td_like, track, liked);
            });

        let s_td_add_pl = Rc::clone(&state_c);
        let w_td_add_pl = Rc::clone(&win_c);
        self.window
            .track_detail_view
            .connect_add_to_playlist(move |track| {
                handle_add_to_playlist_internal(&s_td_add_pl, &w_td_add_pl, track);
            });

        // 6. Upload View
        let s_upload = Rc::clone(&state_c);
        let w_upload = Rc::clone(&win_c);
        self.window.upload_view.connect_upload(move |metadata| {
            let s = Rc::clone(&s_upload);
            let w = Rc::clone(&w_upload);
            glib::spawn_future_local(async move {
                let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel();
                let w_p = Rc::clone(&w);
                glib::spawn_future_local(async move {
                    while let Some(prog) = prog_rx.recv().await {
                        w_p.upload_view.set_progress(prog);
                    }
                });

                let res = s
                    .client
                    .upload_track(metadata, move |prog| {
                        let _ = prog_tx.send(prog);
                    })
                    .await;

                match res {
                    Ok(id) => {
                        info!("Upload finished with track ID {}", id);
                    }
                    Err(e) => {
                        error!("Track upload failed: {}", e);
                        w.upload_view.set_error(&e.to_string());
                    }
                }
            });
        });

        // 7. Settings View
        let s_tok = Rc::clone(&state_c);
        let w_tok = Rc::clone(&win_c);
        self.window.settings_view.connect_token(move |tok| {
            let s = Rc::clone(&s_tok);
            let w = Rc::clone(&w_tok);
            glib::spawn_future_local(async move {
                w.settings_view.set_loading(true);
                w.settings_view.set_status("Verifying token with SoundCloud /me...", false);

                let _ = s.client.session.set_credentials(None, Some(tok)).await;
                match s.client.get_current_user().await {
                    Ok(user) => {
                        let _ = s.db.save_user_profile(&user);
                        apply_auth_ui_state(&w, Some(&user));
                        w.settings_view.set_status(&format!("Connected successfully as @{}!", user.username), false);
                        let _ = sync_user_data_internal(&s, &w).await;
                    }
                    Err(e) => {
                        let _ = s.client.session.clear_credentials().await;
                        apply_auth_ui_state(&w, None);
                        w.settings_view.set_status(&format!("Authentication failed: {}. Please verify that your oauth_token is valid.", e), true);
                    }
                }
                w.settings_view.set_loading(false);
            });
        });

        // Browser cookies are only ever read after one of these two clicks
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window
            .settings_view
            .connect_auto_detect(move || detect_browser_session(&s, &w, CookieSource::ThisSystem));
        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window.settings_view.connect_scan_windows(move || {
            detect_browser_session(&s, &w, CookieSource::WindowsDrive)
        });

        let s_signout = Rc::clone(&state_c);
        let w_signout = Rc::clone(&win_c);
        self.window.settings_view.connect_sign_out(move || {
            let s = Rc::clone(&s_signout);
            let w = Rc::clone(&w_signout);
            glib::spawn_future_local(async move {
                let _ = s.client.session.clear_credentials().await;
                let _ = s.db.clear_account_data();
                s.session_notice_shown.set(false);
                apply_auth_ui_state(&w, None);
                if w.library_view.current_tab() == crate::ui::views::LibraryTab::Likes {
                    w.library_view.set_tracks(Vec::new());
                }
                w.library_view.set_playlists(Vec::new());
                w.settings_view.set_status(
                    "Signed out. Session credentials cleared from keyring.",
                    false,
                );
                let genre = w.stream_view.current_genre();
                refresh_stream_view(&s, &w, &genre).await;
            });
        });

        let s_sync = Rc::clone(&state_c);
        let w_sync = Rc::clone(&win_c);
        self.window.settings_view.connect_sync_library(move || {
            let s = Rc::clone(&s_sync);
            let w = Rc::clone(&w_sync);
            glib::spawn_future_local(async move {
                let _ = sync_user_data_internal(&s, &w).await;
            });
        });

        let s_cid = Rc::clone(&state_c);
        let w_cid = Rc::clone(&win_c);
        self.window.settings_view.connect_save_cid(move |cid| {
            let s = Rc::clone(&s_cid);
            let w = Rc::clone(&w_cid);
            glib::spawn_future_local(async move {
                let _ = s.client.session.set_credentials(Some(cid), None).await;
                w.settings_view
                    .set_status("Client ID saved to system keyring.", false);
            });
        });

        let s_disc = Rc::clone(&state_c);
        let w_disc = Rc::clone(&win_c);
        self.window.settings_view.connect_discover_cid(move || {
            let s = Rc::clone(&s_disc);
            let w = Rc::clone(&w_disc);
            glib::spawn_future_local(async move {
                w.settings_view.set_loading(true);
                match s
                    .client
                    .session
                    .discover_client_id(&reqwest::Client::new())
                    .await
                {
                    Ok(cid) => {
                        w.settings_view.set_client_id(&cid);
                        w.settings_view
                            .set_status(&format!("Discovered valid Client ID: {}", cid), false);
                    }
                    Err(e) => {
                        w.settings_view
                            .set_status(&format!("Discovery failed: {}", e), true);
                    }
                }
                w.settings_view.set_loading(false);
            });
        });

        let w_clear = Rc::clone(&win_c);
        self.window.settings_view.connect_clear_cache(move || {
            let cache_dir = crate::ui::image_loader::get_cache_dir();
            let _ = std::fs::remove_dir_all(&cache_dir);
            let _ = std::fs::create_dir_all(&cache_dir);
            w_clear
                .settings_view
                .set_status("Artwork cache and temporary files cleared.", false);
        });

        // Audio dynamic normalization toggle
        let audio_norm = Arc::clone(&state_c.audio);
        let db_norm = state_c.db.clone();
        self.window
            .settings_view
            .connect_audio_normalization(move |enabled| {
                audio_norm.set_audio_normalization(enabled);
                let _ = db_norm.set_bool_setting("audio_normalization", enabled);
            });

        // Desktop notifications toggle
        let db_notif = state_c.db.clone();
        self.window
            .settings_view
            .connect_desktop_notifications(move |enabled| {
                let _ = db_notif.set_bool_setting("desktop_notifications", enabled);
            });

        // Discord Rich Presence toggle
        let state_rpc = Rc::clone(&state_c);
        self.window
            .settings_view
            .connect_discord_rpc(move |enabled| {
                let _ = state_rpc.db.set_bool_setting("discord_rpc", enabled);
                state_rpc.discord.set_enabled(enabled);
                if enabled && let Some(track) = state_rpc.current_track.borrow().clone() {
                    let is_playing =
                        state_rpc.audio.get_state() == crate::audio::PlaybackState::Playing;
                    let pos = if state_rpc.audio.is_loaded() {
                        state_rpc.audio.get_position_ms()
                    } else {
                        state_rpc.pending_resume_pos.borrow().unwrap_or(0)
                    };
                    state_rpc.discord.update(Some(track), is_playing, pos);
                }
            });

        // Preferences without further effects, or with effects in one place
        let s_pref = Rc::clone(&state_c);
        let w_pref = Rc::clone(&win_c);
        self.window
            .settings_view
            .connect_preference(move |key, enabled| {
                let _ = s_pref.db.set_bool_setting(key, enabled);
                if key == crate::crash::GRAPHICS_CARD_SETTING {
                    crate::crash::leave_safe_graphics();
                    w_pref.show_toast("Restart SoundCloud to apply this");
                }
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                if key == BACKGROUND_SETTING {
                    update_tray(&s_pref);
                }
            });

        let (s, w) = (Rc::clone(&state_c), Rc::clone(&win_c));
        self.window.settings_view.connect_check_updates(move || {
            let (s, w) = (Rc::clone(&s), Rc::clone(&w));
            w.settings_view.set_update_status("Looking…", true);
            glib::spawn_future_local(async move {
                let status = match crate::updates::newer_version().await {
                    Ok(Some(update)) => {
                        let status = format!("Version {} is available.", update.version);
                        offer_update(&s, &w, update);
                        status
                    }
                    Ok(None) => "You have the newest version.".to_string(),
                    Err(e) => {
                        warn!("Could not look for updates: {:#}", e);
                        "Couldn't reach GitHub. Try again later.".to_string()
                    }
                };
                w.settings_view.set_update_status(&status, false);
            });
        });

        // Open SoundCloud Links in App toggle (Linux XDG URL router)
        let win_links = Rc::clone(&win_c);
        #[cfg(target_os = "linux")]
        let db_links = state_c.db.clone();
        self.window
            .settings_view
            .connect_intercept_links(move |enabled| {
                #[cfg(target_os = "linux")]
                {
                    match crate::url_handler::set_linux_web_link_interception(enabled) {
                        Ok(()) => {
                            let _ = db_links
                                .set_bool_setting(crate::url_handler::LINK_SETTING, enabled);
                            let fallback = crate::url_handler::get_fallback_browser_desktop();
                            if enabled {
                                let msg = format!(
                                    "SoundCloud links now open in this app (other links -> {}).",
                                    fallback
                                );
                                win_links.settings_view.set_status(&msg, false);
                                win_links.show_toast("SoundCloud link interception enabled");
                            } else {
                                let msg =
                                    format!("Restored {} as your default web handler.", fallback);
                                win_links.settings_view.set_status(&msg, false);
                                win_links.show_toast("Restored default web browser");
                            }
                        }
                        Err(e) => {
                            warn!("Failed to toggle SoundCloud link interception: {}", e);
                            win_links
                                .settings_view
                                .set_status(&format!("Could not update link handler: {}", e), true);
                            win_links.settings_view.set_intercept_links(!enabled);
                        }
                    }
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = (enabled, &win_links);
                }
            });

        // 8. Notifications View
        let s_notif = Rc::clone(&state_c);
        let w_notif = Rc::clone(&win_c);
        self.window.notifications_view.connect_refresh(move || {
            let s = Rc::clone(&s_notif);
            let w = Rc::clone(&w_notif);
            glib::spawn_future_local(async move {
                w.notifications_view.set_loading(true);
                if let Ok(acts) = s.client.get_activities(30).await {
                    w.notifications_view.set_activities(acts);
                }
                w.notifications_view.set_loading(false);
            });
        });

        let s_notif_play = Rc::clone(&state_c);
        let w_notif_play = Rc::clone(&win_c);
        self.window
            .notifications_view
            .connect_play_track(move |track| {
                spawn_play(&s_notif_play, &w_notif_play, track, 0);
            });

        // 9. Messages View
        let s_msg_ref = Rc::clone(&state_c);
        let w_msg_ref = Rc::clone(&win_c);
        self.window.messages_view.connect_refresh(move || {
            let s = Rc::clone(&s_msg_ref);
            let w = Rc::clone(&w_msg_ref);
            glib::spawn_future_local(async move {
                w.messages_view.set_loading(true);
                if let Ok(convs) = s.client.get_conversations(30).await {
                    w.messages_view.set_conversations(convs);
                }
                w.messages_view.set_loading(false);
            });
        });

        let s_msg_sel = Rc::clone(&state_c);
        let w_msg_sel = Rc::clone(&win_c);
        self.window
            .messages_view
            .connect_select_conversation(move |other_user_id| {
                let s = Rc::clone(&s_msg_sel);
                let w = Rc::clone(&w_msg_sel);
                let request = s.messages_request.begin();
                glib::spawn_future_local(async move {
                    w.messages_view.set_loading(true);
                    let result = s.client.get_conversation_messages(other_user_id, 40).await;
                    if !s.messages_request.is_latest(request) {
                        return; // Another conversation is open now
                    }
                    match result {
                        Ok(msgs) => w.messages_view.set_messages(msgs),
                        Err(e) => {
                            warn!("Could not load conversation: {:#}", e);
                            w.show_toast("Couldn't load this conversation");
                        }
                    }
                    w.messages_view.set_loading(false);
                });
            });

        let s_msg_send = Rc::clone(&state_c);
        let w_msg_send = Rc::clone(&win_c);
        self.window
            .messages_view
            .connect_send_message(move |other_user_id, text: String| {
                let s = Rc::clone(&s_msg_send);
                let w = Rc::clone(&w_msg_send);
                glib::spawn_future_local(async move {
                    w.messages_view.set_loading(true);
                    match s
                        .client
                        .send_conversation_message(other_user_id, &text)
                        .await
                    {
                        Ok(_) => {
                            let request = s.messages_request.begin();
                            if let Ok(msgs) =
                                s.client.get_conversation_messages(other_user_id, 40).await
                                && s.messages_request.is_latest(request)
                                && w.messages_view.current_other_user_id() == Some(other_user_id)
                            {
                                w.messages_view.set_messages(msgs);
                            }
                        }
                        Err(e) => {
                            warn!("Message was not sent: {:#}", e);
                            w.messages_view.restore_message_text(&text);
                            w.show_toast("Your message wasn't sent");
                        }
                    }
                    w.messages_view.set_loading(false);
                });
            });

        // 10. Profile Update
        let s_prof = Rc::clone(&state_c);
        let w_prof = Rc::clone(&win_c);
        self.window
            .settings_view
            .connect_update_profile(move |edit| {
                let s = Rc::clone(&s_prof);
                let w = Rc::clone(&w_prof);
                glib::spawn_future_local(async move {
                    w.settings_view.set_loading(true);
                    w.settings_view
                        .set_status("Updating profile info on SoundCloud...", false);

                    if let Some(ref av_p) = edit.avatar_path
                        && let Err(e) = s.client.upload_avatar(av_p).await
                    {
                        warn!("Could not upload avatar: {}", e);
                    }

                    match s
                        .client
                        .update_profile(
                            &edit.username,
                            edit.bio.as_deref(),
                            edit.city.as_deref(),
                            edit.country_code.as_deref(),
                        )
                        .await
                    {
                        Ok(updated_user) => {
                            let _ = s.db.save_user_profile(&updated_user);
                            w.settings_view.set_user_profile(Some(&updated_user));
                            w.update_user_profile(Some(&updated_user));
                            w.settings_view
                                .set_status("Profile updated successfully on SoundCloud!", false);
                        }
                        Err(e) => {
                            w.settings_view
                                .set_status(&format!("Failed to update profile: {}", e), true);
                        }
                    }
                    w.settings_view.set_loading(false);
                });
            });
    }

    /// Housekeeping that should not delay the first frame.
    fn run_startup_maintenance(&self) {
        let db = self.state.db.clone();
        let window = Rc::clone(&self.window);
        glib::spawn_future_local(async move {
            let repaired = tokio::task::spawn_blocking(move || {
                if let Err(e) = db.prune() {
                    warn!("Database cleanup failed: {}", e);
                }
                crate::ui::image_loader::prune_disk_cache();
                db.remove_broken_stashes().unwrap_or(0)
            })
            .await
            .unwrap_or(0);
            if repaired > 0 {
                window.show_toast(&format!(
                    "{} broken offline download(s) removed. Please download them again.",
                    repaired
                ));
            }
        });
    }

    /// Re-applies the saved choice when another program (usually a browser making itself the
    /// default) took web links over since the last launch.
    #[cfg(target_os = "linux")]
    fn restore_link_handling(&self) {
        use crate::url_handler;

        let active = url_handler::is_linux_web_link_interception_enabled();
        let wanted = active
            || self
                .state
                .db
                .get_bool_setting(url_handler::LINK_SETTING, false);
        self.window.settings_view.set_intercept_links(wanted);
        if active {
            // Also records choices made before this setting was stored
            let _ = self
                .state
                .db
                .set_bool_setting(url_handler::LINK_SETTING, true);
        } else if wanted {
            let window = Rc::clone(&self.window);
            glib::spawn_future_local(async move {
                let result = tokio::task::spawn_blocking(|| {
                    url_handler::set_linux_web_link_interception(true)
                })
                .await;
                if let Ok(Err(e)) = result {
                    warn!("Could not restore SoundCloud link handling: {:#}", e);
                    window.settings_view.set_intercept_links(false);
                }
            });
        }
    }

    /// After a crash, points the user to the report so it can be sent to the developer.
    fn offer_crash_report(&self) {
        if !crate::crash::last_run().crashed {
            return;
        }
        let window = self.window.window().downgrade();
        self.window.show_action_toast(
            "SoundCloud closed unexpectedly last time",
            "Show report",
            move || {
                let file = gtk4::gio::File::for_path(crate::crash::report_path());
                gtk4::FileLauncher::new(Some(&file)).open_containing_folder(
                    window.upgrade().as_ref(),
                    gtk4::gio::Cancellable::NONE,
                    |result| {
                        if let Err(e) = result {
                            warn!("Could not open the report's folder: {}", e);
                        }
                    },
                );
            },
        );
    }

    /// Adapts to drawing without the graphics card, and tells when crashes are the reason for it.
    fn watch_graphics(&self) {
        // Says in the log which way of drawing GTK chose, for reports of a slow app
        self.window.window().connect_map(|window| {
            if let Some(renderer) = window.renderer() {
                let name = renderer.type_().name();
                info!("Drawing with {name}");
                if name == "GskCairoRenderer" {
                    crate::ui::fitted::enable();
                }
            }
        });
        glib::timeout_add_local_once(crate::crash::SETTLED_AFTER, crate::crash::settled);
        if crate::crash::uses_safe_graphics() {
            let window = Rc::downgrade(&self.window);
            self.window.show_action_toast(
                "The graphics card is off because the app kept crashing",
                "Use it again",
                move || {
                    crate::crash::leave_safe_graphics();
                    if let Some(window) = window.upgrade() {
                        window.show_toast("Restart SoundCloud to use the graphics card");
                    }
                },
            );
        }
    }

    fn load_initial_data(&self) {
        self.run_startup_maintenance();
        self.watch_graphics();
        self.offer_crash_report();

        // Restore window geometry (width, height, maximized) across restarts
        let saved_w = self
            .state
            .db
            .get_setting("window_width")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i32>().ok())
            .filter(|&w| (640..=7680).contains(&w));
        let saved_h = self
            .state
            .db
            .get_setting("window_height")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i32>().ok())
            .filter(|&h| (480..=4320).contains(&h));
        if let (Some(w), Some(h)) = (saved_w, saved_h) {
            self.window.window().set_default_size(w, h);
            self.window.normal_size.set((w, h));
        }
        if self.state.db.get_bool_setting("window_maximized", false) {
            self.window.window().maximize();
        }

        // Restore sidebar collapse state if previously saved
        if let Ok(Some(col_str)) = self.state.db.get_setting("sidebar_collapsed")
            && (col_str == "true" || col_str == "1")
        {
            self.window.sidebar().set_collapsed(true);
        }

        // Restore saved volume, shuffle, and repeat preferences
        let saved_vol = self
            .state
            .db
            .get_setting("playback_volume")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<f64>().ok())
            .map(|v| v.clamp(0.0, 1.0))
            .unwrap_or(1.0);
        self.state.audio.set_volume(saved_vol);
        self.window.player_bar().set_volume(saved_vol);

        let saved_shuffle = self.state.db.get_bool_setting("playback_shuffle", false);
        let saved_repeat = self
            .state
            .db
            .get_setting("playback_repeat")
            .ok()
            .flatten()
            .map(|s| repeat_mode_from_str(&s))
            .unwrap_or(crate::audio::types::RepeatMode::Off);
        {
            let q_arc = self.state.audio.get_queue();
            let mut q = q_arc.lock().unwrap();
            q.set_shuffle(saved_shuffle);
            q.repeat_mode = saved_repeat;
        }
        self.window.player_bar().set_shuffle(saved_shuffle);
        self.window
            .library_view
            .playlist_view
            .set_shuffle_active(saved_shuffle);
        self.window.player_bar().set_repeat_mode(saved_repeat);

        // Restore audio normalization setting
        let norm_enabled = self.state.db.get_bool_setting("audio_normalization", false);
        self.state.audio.set_audio_normalization(norm_enabled);
        self.window
            .settings_view
            .set_audio_normalization(norm_enabled);

        // Restore desktop notifications setting
        let notif_enabled = self
            .state
            .db
            .get_bool_setting("desktop_notifications", true);
        self.window
            .settings_view
            .set_desktop_notifications(notif_enabled);

        // Restore Discord Rich Presence setting
        let discord_enabled = self.state.db.get_bool_setting("discord_rpc", true);
        self.window.settings_view.set_discord_rpc(discord_enabled);

        for &(key, default) in crate::ui::views::settings::PREFERENCES {
            let enabled = self.state.db.get_bool_setting(key, default);
            self.window.settings_view.set_preference(key, enabled);
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        update_tray(&self.state);
        check_for_updates(&self.state, &self.window);

        // Restore SoundCloud link handling
        #[cfg(target_os = "linux")]
        self.restore_link_handling();

        // Apply Carbon Monochrome theme
        crate::ui::theme::apply_theme(crate::ui::theme::AppTheme::CarbonMonochrome);

        let state_c = Rc::clone(&self.state);
        let win_c = Rc::clone(&self.window);

        // Load credentials and verify active user session
        glib::spawn_future_local(async move {
            let cid = state_c.client.session.get_client_id().await;
            win_c.settings_view.set_client_id(&cid);

            // 1. Show cached profile immediately if available from previous sessions
            if let Ok(Some(cached_user)) = state_c.db.get_user_profile() {
                win_c.settings_view.set_user_profile(Some(&cached_user));
                win_c.update_user_profile(Some(&cached_user));
            }

            // Guests stay guests: a browser session is only looked up from Settings > Auto-Detect,
            // so signing out is permanent until the user connects again.

            // 2. Verify live session and sync data
            if state_c.client.session.is_authenticated().await {
                match state_c.client.get_current_user().await {
                    Ok(user) => {
                        let _ = state_c.db.save_user_profile(&user);
                        apply_auth_ui_state(&win_c, Some(&user));
                        info!("Session active for user @{}", user.username);
                        let _ = sync_user_data_internal(&state_c, &win_c).await;

                        // Load initial notifications
                        let s_notif_init = Rc::clone(&state_c);
                        let w_notif_init = Rc::clone(&win_c);
                        glib::spawn_future_local(async move {
                            w_notif_init.notifications_view.set_loading(true);
                            if let Ok(acts) = s_notif_init.client.get_activities(30).await {
                                w_notif_init.notifications_view.set_activities(acts);
                            }
                            w_notif_init.notifications_view.set_loading(false);
                        });

                        // Load initial messages
                        let s_msg_init = Rc::clone(&state_c);
                        let w_msg_init = Rc::clone(&win_c);
                        glib::spawn_future_local(async move {
                            w_msg_init.messages_view.set_loading(true);
                            if let Ok(convs) = s_msg_init.client.get_conversations(30).await {
                                w_msg_init.messages_view.set_conversations(convs);
                            }
                            w_msg_init.messages_view.set_loading(false);
                        });
                    }
                    Err(e) => {
                        let err_msg = e.to_string();
                        if err_msg.contains("401") || err_msg.contains("Unauthorized") {
                            warn!(
                                "Saved SoundCloud session rejected (401 Unauthorized); clearing expired token so public discovery & playback keep working"
                            );
                            let _ = state_c.client.session.clear_credentials().await;
                            apply_auth_ui_state(&win_c, None);
                            win_c.settings_view.set_status(
                                "Saved session expired. Sign in again in Settings (public playback & discovery remain active).",
                                true,
                            );
                            // Refresh Home Page charts cleanly without the expired OAuth header
                            let s_reload = Rc::clone(&state_c);
                            let w_reload = Rc::clone(&win_c);
                            glib::spawn_future_local(async move {
                                let genre = w_reload.stream_view.current_genre();
                                refresh_stream_view(&s_reload, &w_reload, &genre).await;
                            });
                        } else {
                            warn!(
                                "Saved session verification failed (offline or network error): {}",
                                e
                            );
                            // Keep cached profile if network is down
                            if state_c.db.get_user_profile().ok().flatten().is_none() {
                                apply_auth_ui_state(&win_c, None);
                            }
                        }
                    }
                }
            } else {
                apply_auth_ui_state(&win_c, None);
                if let Ok(pls) = state_c.db.get_cached_playlists() {
                    win_c.library_view.set_playlists(pls);
                }
            }
        });

        // Load initial discover charts & search explore suggestions
        let s_charts = Rc::clone(&self.state);
        let w_charts = Rc::clone(&self.window);
        glib::spawn_future_local(async move {
            w_charts.stream_view.show_skeleton();
            refresh_stream_view(&s_charts, &w_charts, "my_stream").await;
            load_search_explore_internal(&s_charts, &w_charts).await;
        });

        // Load cached liked tracks and playlists immediately into library
        let s_lib = Rc::clone(&self.state);
        let w_lib = Rc::clone(&self.window);
        if let Ok(liked) = s_lib.db.get_liked_tracks() {
            w_lib.library_view.set_tracks(liked);
        }
        if let Ok(cached_pls) = s_lib.db.get_cached_playlists()
            && !cached_pls.is_empty()
        {
            w_lib.library_view.set_playlists(cached_pls);
        }

        // Periodic background two-way sync every 3 minutes so changes on mobile/web appear automatically
        let s_bg = Rc::clone(&self.state);
        let w_bg = Rc::clone(&self.window);
        glib::timeout_add_local(Duration::from_secs(180), move || {
            let s = Rc::clone(&s_bg);
            let w = Rc::clone(&w_bg);
            glib::spawn_future_local(async move {
                if s.client.session.is_authenticated().await {
                    refresh_likes_live(&s, &w).await;
                    refresh_playlists_live(&s, &w).await;
                }
            });
            glib::ControlFlow::Continue
        });

        // Restore last played track & exact playback position from database
        if let Ok(Some(mut saved)) = self.state.db.get_playback_state() {
            if self.state.db.is_track_liked(saved.track.id) {
                saved.track.user_favorite = Some(true);
            }
            info!(
                "Restoring last played track on startup: '{}' by {} at position {}ms",
                saved.track.title,
                saved
                    .track
                    .user
                    .as_ref()
                    .map(|u| u.username.as_str())
                    .unwrap_or("Unknown Artist"),
                saved.position_ms
            );
            let samples =
                playback::cached_waveform(&self.state, saved.track.id).unwrap_or_else(|| {
                    playback::spawn_waveform_fetch(&self.state, &self.window, &saved.track);
                    crate::api::waveform::generate_synthetic_waveform(
                        saved.track.id,
                        crate::api::waveform::SYNTHETIC_POINTS,
                    )
                });
            self.window.set_now_playing(Some(saved.track.id));

            self.window
                .player_bar()
                .set_track(&saved.track, samples.clone());
            self.window
                .player_bar()
                .update_position(saved.position_ms, saved.track.duration);
            self.window.player_bar().update_playback_state(false);

            self.window.mini_player().set_track(&saved.track, samples);
            self.window
                .mini_player()
                .update_position(saved.position_ms, saved.track.duration);
            self.window.mini_player().update_playback_state(false);

            *self.state.current_track.borrow_mut() = Some(saved.track.clone());
            *self.state.pending_resume_pos.borrow_mut() = Some(saved.position_ms);
            refresh_bookmarks_ui(
                &self.state,
                &self.window,
                saved.track.id,
                saved.track.duration,
            );
            self.state.audio.get_queue().lock().unwrap().current = Some(saved.track.clone());

            let mpris_holder = Rc::clone(&self.state.mpris);
            let track_c = saved.track;
            let resume_pos = saved.position_ms;
            glib::spawn_future_local(async move {
                if let Some(m) = mpris_service(&mpris_holder) {
                    m.handler.set_position_micros(resume_pos * 1000);
                    m.update_metadata(Some(&track_c)).await;
                    m.update_status(crate::mpris::PlaybackStatus::Paused).await;
                    m.emit_seeked(resume_pos * 1000).await;
                }
            });
        }

        // Fill the queue popover, so it isn't blank before the first track plays
        let restored = self.state.current_track.borrow().clone();
        let queue = self.state.audio.get_queue();
        let mut queue = queue.lock().unwrap();
        if restored.is_some()
            && let Some(saved) = self.state.db.get_queue()
        {
            queue.items = saved.items;
            queue.original_pool = saved.pool;
        }
        self.window
            .player_bar()
            .update_queue(restored.as_ref(), &queue.items);
        drop(queue);

        if let Ok(Some(json)) = self.state.db.get_setting("recent_searches")
            && let Ok(recent) = serde_json::from_str(&json)
        {
            self.window.search_view.set_recent(recent);
        }

        // Initialize dynamic personalized genre tabs based on the user's algorithm and listening history
        refresh_personalized_genres(&self.state, &self.window);
    }

    pub fn open_soundcloud_url(&self, raw_url: &str) {
        open_soundcloud_url_internal(&self.state, &self.window, raw_url);
    }
}

fn repeat_mode_to_str(mode: crate::audio::types::RepeatMode) -> &'static str {
    match mode {
        crate::audio::types::RepeatMode::Off => "off",
        crate::audio::types::RepeatMode::All => "all",
        crate::audio::types::RepeatMode::One => "one",
    }
}

fn repeat_mode_from_str(s: &str) -> crate::audio::types::RepeatMode {
    match s {
        "all" => crate::audio::types::RepeatMode::All,
        "one" => crate::audio::types::RepeatMode::One,
        _ => crate::audio::types::RepeatMode::Off,
    }
}

/// Setting: closing the window doesn't stop the music.
pub const BACKGROUND_SETTING: &str = "keep_playing_when_closed";

/// Saves everything the next launch restores.
fn save_session(state: &AppState, window: &MainWindow) {
    save_window_geometry(&state.db, window);
    save_volume(&state.db, window.player_bar().volume());
    playback::save_position(state);
    playback::save_queue(&state.db, &state.audio.get_queue());
}

/// Takes the window away and lets the music play on.
fn continue_in_background(state: &AppState, window: &MainWindow) {
    save_session(state, window);
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let in_tray = state.tray.borrow().as_ref().is_some_and(|t| t.is_shown());
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let in_tray = false;

    // Without an icon to click, the taskbar keeps the window reachable
    #[cfg(not(target_os = "linux"))]
    if in_tray {
        window.window().set_visible(false);
    } else {
        window.window().minimize();
    }
    #[cfg(target_os = "linux")]
    {
        window.window().set_visible(false);
        if !in_tray && let Some(app) = window.window().application() {
            let note = gtk4::gio::Notification::new("SoundCloud is still running");
            note.set_body(Some("Open it again to bring the window back."));
            app.send_notification(Some("now-playing"), &note);
        }
    }
}

/// Adds or removes the tray icon, to match the setting.
#[cfg(any(target_os = "linux", target_os = "windows"))]
fn update_tray(state: &Rc<AppState>) {
    if !state.db.get_bool_setting(BACKGROUND_SETTING, false) {
        state.tray.borrow_mut().take();
        return;
    }
    if state.tray.borrow().is_some() {
        return;
    }
    let state = Rc::clone(state);
    glib::spawn_future_local(async move {
        match crate::tray::Tray::start(state.commands.clone()).await {
            // The switch may have been turned off again meanwhile
            Ok(tray) if state.db.get_bool_setting(BACKGROUND_SETTING, false) => {
                *state.tray.borrow_mut() = Some(Rc::new(tray));
                update_tray_text(&state);
            }
            Ok(_) => {}
            Err(e) => warn!("Could not create the tray icon: {}", e),
        }
    });
}

/// Shows the current track when pointing at the tray icon.
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) fn update_tray_text(state: &AppState) {
    let Some(tray) = state.tray.borrow().clone() else {
        return;
    };
    let text = state
        .current_track
        .borrow()
        .as_ref()
        .map(|t| format!("{} by {}", t.title, t.artist_name()))
        .unwrap_or_default();
    glib::spawn_future_local(async move { tray.set_playing(text).await });
}

/// Tells the user about a new version, at most once a day.
fn check_for_updates(state: &Rc<AppState>, window: &Rc<MainWindow>) {
    let (state, window) = (Rc::clone(state), Rc::clone(window));
    drop(tokio::task::spawn_blocking(crate::updates::clean_up));
    // After the start is over, so it never competes with loading music
    glib::timeout_add_local_once(Duration::from_secs(15), move || {
        if !crate::updates::begin_check(&state.db) {
            return;
        }
        glib::spawn_future_local(async move {
            match crate::updates::newer_version().await {
                Ok(Some(update)) => offer_update(&state, &window, update),
                Ok(None) => {}
                Err(e) => warn!("Could not look for updates: {:#}", e),
            }
        });
    });
}

fn offer_update(state: &Rc<AppState>, window: &Rc<MainWindow>, update: crate::updates::Update) {
    let (state, main_window) = (Rc::clone(state), Rc::clone(window));
    crate::ui::update_dialog::show(window.window(), update, move |program| {
        info!("Restarting into the new version");
        wind_down(&state, &main_window);
        crate::updates::restart(&program);
    });
}

/// Saves the session, then exits.
fn shut_down(state: &AppState, window: &MainWindow) -> ! {
    info!("Shutting down");
    wind_down(state, window);
    std::process::exit(0)
}

/// Saves the session and ends everything that runs beside the app.
fn wind_down(state: &AppState, window: &MainWindow) {
    save_session(state, window);
    if let Some(gtk_app) = window.window().application() {
        gtk_app.withdraw_notification("now-playing");
    }
    state.discord.clear();
    state.audio.terminate();
    #[cfg(target_os = "windows")]
    crate::tray::remove();
    std::thread::sleep(Duration::from_millis(25)); // Let the Discord thread send its clear
    crate::crash::end();
}

fn save_volume(db: &Database, volume: f64) {
    let _ = db.set_setting("playback_volume", &format!("{:.3}", volume));
}

fn save_window_geometry(db: &Database, window: &MainWindow) {
    if window.is_mini_player.get() {
        let (w, h) = window.normal_size.get();
        if w >= 640 && h >= 480 {
            let _ = db.set_setting("window_width", &w.to_string());
            let _ = db.set_setting("window_height", &h.to_string());
        }
        let _ = db.set_bool_setting("window_maximized", false);
        return;
    }
    let win = window.window();
    if !win.is_visible() {
        return; // Saved when it was hidden
    }
    let maximized = win.is_maximized();
    let _ = db.set_bool_setting("window_maximized", maximized);
    if !maximized {
        let w = win.width();
        let h = win.height();
        if w >= 640 && h >= 480 {
            let _ = db.set_setting("window_width", &w.to_string());
            let _ = db.set_setting("window_height", &h.to_string());
        }
    }
}

pub(crate) fn send_now_playing_notification(state: &AppState, window: &MainWindow, track: &Track) {
    if !state.db.get_bool_setting("desktop_notifications", true) {
        return;
    }
    if window.window().is_active() {
        return;
    }
    // GLib has no notifications on Windows
    #[cfg(target_os = "windows")]
    crate::tray::notify(&state.commands, &track.title, track.artist_name());
    #[cfg(not(target_os = "windows"))]
    if let Some(gtk_app) = window.window().application() {
        let notif = gtk4::gio::Notification::new(&track.title);
        notif.set_body(Some(track.artist_name()));
        let icon = gtk4::gio::ThemedIcon::new("org.cloudpulse.SoundCloud");
        notif.set_icon(&icon);
        gtk_app.send_notification(Some("now-playing"), &notif);
    }
}

fn open_soundcloud_url_internal(state: &Rc<AppState>, window: &Rc<MainWindow>, raw_url: &str) {
    let trimmed = raw_url.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    info!("Opening SoundCloud URL in app: {}", trimmed);
    window.window().present();
    window.show_toast("Opening SoundCloud link...");

    let s = Rc::clone(state);
    let w = Rc::clone(window);
    glib::spawn_future_local(async move {
        match s.client.resolve_url(&trimmed).await {
            Ok(crate::api::client::ResolvedSoundCloudUrl::Track(track)) => {
                let title = track.title.clone();
                show_track_detail_internal(&s, &w, track.clone());
                playback::play_track(&s, &w, track, 0).await;
                w.show_toast(&format!("Playing '{}'", title));
            }
            Ok(crate::api::client::ResolvedSoundCloudUrl::Playlist(mut pl)) => {
                let pl_id = pl.id;
                let pl_title = pl.title.clone();
                let has_full_tracks = !pl.tracks.is_empty()
                    && pl.tracks.iter().all(|t| t.title != "SoundCloud Track");
                if has_full_tracks {
                    show_playlist_page(&s, &w, pl_id);
                    stamp_liked_tracks(&s.db, &mut pl.tracks);
                    w.library_view.playlist_view.open_playlist_detail(pl);
                } else {
                    open_playlist(&s, &w, pl_id);
                }
                w.show_toast(&format!("Opened playlist '{}'", pl_title));
            }
            Ok(crate::api::client::ResolvedSoundCloudUrl::User(user)) => {
                let uname = user.username.clone();
                show_artist_profile_internal(&s, &w, user.id);
                w.show_toast(&format!("Opened @{}", uname));
            }
            Err(e) => {
                warn!("Failed to resolve SoundCloud URL '{}': {}", trimmed, e);
                w.show_toast("Could not open SoundCloud link");
            }
        }
    });
}

fn refresh_personalized_genres(state: &AppState, window: &MainWindow) {
    let mut genres = vec![
        ("Personal Stream".to_string(), "my_stream".to_string()),
        ("Mixed For You".to_string(), "mixed_for_you".to_string()),
    ];

    if let Ok(user_genres) = state.db.get_user_top_genres(6) {
        for g in user_genres {
            if !genres.iter().any(|(_, k)| k.eq_ignore_ascii_case(&g)) {
                genres.push((g.clone(), g));
            }
        }
    }

    if genres.len() < 5 {
        genres.push(("Trending".to_string(), "trending".to_string()));
    }

    window.stream_view.set_genres(genres);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CookieSource {
    ThisSystem,
    WindowsDrive,
}

/// Looks for a SoundCloud session in browser profiles and connects with the first valid one.
fn detect_browser_session(state: &Rc<AppState>, window: &Rc<MainWindow>, source: CookieSource) {
    let s = Rc::clone(state);
    let w = Rc::clone(window);
    glib::spawn_future_local(async move {
        let settings = &w.settings_view;
        settings.set_loading(true);
        settings.offer_windows_scan(false);
        settings.set_status("Looking for a SoundCloud session…", false);
        let report = tokio::task::spawn_blocking(move || match source {
            CookieSource::ThisSystem => browser_cookies::scan_for_soundcloud_cookies_report(),
            CookieSource::WindowsDrive => browser_cookies::scan_mounted_windows_cookies_report(),
        })
        .await
        .unwrap_or_default();

        let mut last_err = None;
        for token in report.tokens {
            settings.set_status("Session found. Checking it with SoundCloud…", false);
            match s.client.validate_oauth_token(&token).await {
                Ok(user) => {
                    if let Err(e) = s.client.session.set_oauth_token(&token).await {
                        warn!("Session could not be saved: {:#}", e);
                        w.show_toast("Connected, but the session couldn't be saved");
                    }
                    *s.client.session.user_id.write().await = Some(user.id);
                    let _ = s.db.save_user_profile(&user);
                    apply_auth_ui_state(&w, Some(&user));
                    let _ = sync_user_data_internal(&s, &w).await;
                    settings.set_status(&format!("Connected as @{}", user.username), false);
                    settings.set_loading(false);
                    return;
                }
                Err(e) => {
                    warn!("Browser session rejected: {:#}", e);
                    last_err = Some(e);
                }
            }
        }

        let message = if !report.app_bound_v20_browsers.is_empty() {
            format!(
                "Found a SoundCloud cookie in {}, but Windows App-Bound encryption stops other apps from reading it. Paste your oauth_token below, or sign in with Firefox, Zen, Brave or Opera.",
                report.app_bound_v20_browsers.join(", ")
            )
        } else if !report.locked_browsers.is_empty() {
            let browsers = report.locked_browsers.join(", ");
            format!(
                "{browsers} is locking its cookies. Close it briefly and try again, or paste your oauth_token below."
            )
        } else if let Some(e) = last_err {
            format!(
                "The browser session is no longer valid ({e}). Reload soundcloud.com in your browser and try again."
            )
        } else {
            "No SoundCloud session found. Sign in to soundcloud.com in your browser first, or paste your oauth_token below.".to_string()
        };
        settings.set_status(&message, true);
        settings.offer_windows_scan(
            source == CookieSource::ThisSystem && browser_cookies::has_mounted_windows_profiles(),
        );
        settings.set_loading(false);
    });
}

fn apply_auth_ui_state(window: &MainWindow, user: Option<&crate::models::user::UserProfile>) {
    let authed = user.is_some();
    window.settings_view.set_user_profile(user);
    window.update_user_profile(user);
    window.stream_view.set_authenticated(authed);
    window.library_view.set_authenticated(authed);
    window
        .library_view
        .playlist_view
        .set_current_user_id(user.map(|u| u.id));
    if let Some(u) = user {
        window.messages_view.set_current_user_id(u.id);
    }
}

fn stamp_liked_tracks(db: &Database, tracks: &mut [Track]) {
    let liked_ids = db.get_liked_track_ids();
    for t in tracks.iter_mut() {
        if liked_ids.contains(&t.id) {
            t.user_favorite = Some(true);
        } else if t.user_favorite.is_none() {
            t.user_favorite = Some(false);
        }
    }
}

async fn refresh_stream_view(state: &Rc<AppState>, window: &Rc<MainWindow>, genre: &str) {
    let request = state.stream_request.begin();
    window.stream_view.set_loading(true);
    let result = state.client.get_charts(genre, 25, 0).await;
    if !state.stream_request.is_latest(request) {
        return; // Another genre was picked meanwhile
    }
    match result {
        Ok(mut tracks) => {
            stamp_liked_tracks(&state.db, &mut tracks);
            window.stream_view.set_tracks(tracks);
        }
        Err(e) => {
            warn!("Failed to fetch stream '{}': {:#}", genre, e);
            window.stream_view.set_error();
        }
    }
    window.stream_view.set_loading(false);
}

async fn load_search_explore_internal(state: &Rc<AppState>, window: &Rc<MainWindow>) {
    window.search_view.set_loading(true);
    let mut tracks = match state.client.get_mixed_selections().await {
        Ok(t) if !t.is_empty() => t,
        _ => state
            .client
            .get_charts("trending", 20, 0)
            .await
            .unwrap_or_default(),
    };
    stamp_liked_tracks(&state.db, &mut tracks);

    // Build personalized Explore suggestions from the user's top genres & recommended artists
    let mut suggestions: Vec<String> = Vec::new();
    fn push_unique(list: &mut Vec<String>, s: &str) {
        let trimmed = s.trim();
        if trimmed.len() >= 2
            && trimmed.len() <= 36
            && !list.iter().any(|x| x.eq_ignore_ascii_case(trimmed))
        {
            list.push(trimmed.to_string());
        }
    }

    if let Ok(top_genres) = state.db.get_user_top_genres(6) {
        for g in top_genres {
            push_unique(&mut suggestions, &g);
        }
    }
    for t in &tracks {
        if let Some(ref g) = t.genre {
            push_unique(&mut suggestions, g);
        }
        if suggestions.len() >= 8 {
            break;
        }
    }
    for t in &tracks {
        push_unique(&mut suggestions, t.artist_name());
        if suggestions.len() >= 10 {
            break;
        }
    }
    if suggestions.len() < 4 {
        for fallback in [
            "Trending",
            "Podcasts",
            "Audiobooks",
            "Ambient",
            "Acoustic",
            "Indie",
        ] {
            push_unique(&mut suggestions, fallback);
        }
    }

    window.search_view.set_explore_suggestions(suggestions);
    window.search_view.set_explore_tracks(tracks);
    window.search_view.set_loading(false);
}

async fn refresh_likes_live(state: &Rc<AppState>, window: &Rc<MainWindow>) {
    window.library_view.set_loading(true);
    match state.client.get_my_liked_tracks(200).await {
        Ok(likes) => {
            if let Err(e) = state.db.merge_liked_tracks(&likes.items, likes.complete) {
                warn!("Failed to persist synced liked tracks: {}", e);
            }
            // Show the merged local list: it also has likes older than the synced pages
            if window.library_view.current_tab() == crate::ui::views::LibraryTab::Likes
                && let Ok(tracks) = state.db.get_liked_tracks()
            {
                window.library_view.set_tracks(tracks);
            }
            if let Some(ref cur) = *state.current_track.borrow() {
                let is_liked = state.db.is_track_liked(cur.id);
                window.player_bar().update_like_ui(is_liked);
                window.mini_player().set_liked(is_liked);
            }
            info!("Synced {} liked tracks from SoundCloud", likes.items.len());
        }
        Err(e) => {
            warn!("Could not refresh liked tracks: {:#}", e);
            notice_expired_session(state, window, &e);
        }
    }
    window.library_view.set_loading(false);
}

/// Tells the user once per launch that SoundCloud no longer accepts the saved session.
fn notice_expired_session(state: &AppState, window: &MainWindow, err: &anyhow::Error) {
    if is_unauthorized(err) && !state.session_notice_shown.replace(true) {
        window.show_toast("Your SoundCloud session expired. Sign in again from Settings.");
        window
            .settings_view
            .set_status("Session expired. Sign out and connect again.", true);
    }
}

/// Stores a synced playlist list; an incomplete one never removes cached playlists.
fn store_playlists(db: &Database, playlists: &Synced<crate::models::playlist::Playlist>) {
    let stored = if playlists.complete {
        db.cache_playlists(&playlists.items)
    } else {
        db.merge_playlists(&playlists.items)
    };
    if let Err(e) = stored {
        warn!("Failed to cache synced playlists: {}", e);
    }
}

async fn refresh_playlists_live(state: &Rc<AppState>, window: &Rc<MainWindow>) {
    window.library_view.set_loading(true);
    match state.client.get_my_playlists(100).await {
        Ok(playlists) => {
            store_playlists(&state.db, &playlists);
            info!("Synced {} playlists from SoundCloud", playlists.items.len());
            if let Ok(cached) = state.db.get_cached_playlists() {
                window.library_view.set_playlists(cached);
            }
        }
        Err(e) => {
            warn!("Could not refresh user playlists: {:#}", e);
            notice_expired_session(state, window, &e);
        }
    }
    window.library_view.set_loading(false);
}

/// Opens a playlist's detail page, unless the user opened another one while this was loading.
/// Opens a page, as it was left if it is still loaded.
fn go_to(state: &Rc<AppState>, window: &Rc<MainWindow>, place: Place) {
    // A page that is still loading must not open over this one later
    state.detail_request.begin();
    state.playlist_request.begin();
    window.library_view.playlist_view.set_loading(false);
    match &place {
        Place::Discover(genre) => {
            window.stream_view.open_genre(genre);
            window.show_view("discover");
        }
        Place::Search { query, filter } => {
            window.search_view.open(query, *filter);
            window.show_view("search");
        }
        Place::Library(tab) => {
            window.library_view.open_tab(*tab);
            window.show_view("library");
        }
        Place::Playlist(id) => {
            if !window.library_view.playlist_view.reopen_detail(*id) {
                return open_playlist(state, window, *id);
            }
            window.library_view.show_playlists_tab();
            window.show_view("library");
        }
        Place::Artist(id) => {
            if window.artist_profile_view.current_artist_id() != Some(*id) {
                return show_artist_profile_internal(state, window, *id);
            }
            window.show_view("artist_profile");
        }
        Place::Track(track) => {
            if window.track_detail_view.current_track_id() != Some(track.id) {
                return show_track_detail_internal(state, window, (**track).clone());
            }
            window.show_view("track_detail");
        }
        Place::Upload => window.show_view("upload"),
        Place::Settings => window.show_view("settings"),
    }
    state.history.borrow_mut().visit(place);
}

/// One page back or forward, if there is one. Going back first closes an enlarged cover.
fn step_through_history(state: &Rc<AppState>, window: &Rc<MainWindow>, forward: bool) {
    if window.close_cover() && !forward {
        return;
    }
    let place = {
        let mut history = state.history.borrow_mut();
        if forward {
            history.forward()
        } else {
            history.back()
        }
    };
    if let Some(place) = place {
        go_to(state, window, place);
    }
}

fn show_playlist_page(state: &AppState, window: &MainWindow, pl_id: u64) {
    state.detail_request.begin();
    window.library_view.show_playlists_tab();
    window.show_view("library");
    state.history.borrow_mut().visit(Place::Playlist(pl_id));
}

/// Opens a playlist with its tracks as they are on SoundCloud now.
fn open_playlist(state: &Rc<AppState>, window: &Rc<MainWindow>, pl_id: u64) {
    show_playlist_page(state, window, pl_id);
    let (state, window) = (Rc::clone(state), Rc::clone(window));
    glib::spawn_future_local(async move {
        open_playlist_detail_live(&state, &window, pl_id).await;
    });
}

/// Loads a playlist again after a change, unless the user has left it.
async fn reload_playlist(state: &Rc<AppState>, window: &Rc<MainWindow>, pl_id: u64) {
    if window.library_view.playlist_view.shows(pl_id) {
        open_playlist_detail_live(state, window, pl_id).await;
    }
}

async fn open_playlist_detail_live(state: &Rc<AppState>, window: &Rc<MainWindow>, pl_id: u64) {
    let request = state.playlist_request.begin();
    let view = &window.library_view.playlist_view;
    view.begin_detail_loading(pl_id);
    let result = state.client.get_playlist_details(pl_id).await;
    if !state.playlist_request.is_latest(request) {
        return;
    }
    match result {
        Ok(mut detail) => {
            stamp_liked_tracks(&state.db, &mut detail.tracks);
            view.open_playlist_detail(detail);
            refresh_playlist_download(state, window);
            let is_shuf = state.audio.get_queue().lock().unwrap().shuffle;
            view.set_shuffle_active(is_shuf);
        }
        Err(e) => {
            warn!("Failed to load playlist {}: {:#}", pl_id, e);
            view.cancel_detail_loading();
            if !view.is_detail_visible() {
                let mut history = state.history.borrow_mut();
                let was_open = *history.current() == Place::Playlist(pl_id);
                history.forget(&Place::Playlist(pl_id));
                if was_open {
                    history.visit(Place::Library(crate::ui::views::LibraryTab::Playlists));
                }
            }
            window.show_toast("Couldn't load this playlist");
        }
    }
    view.set_loading(false);
}

fn handle_add_to_playlist_internal(state: &Rc<AppState>, window: &Rc<MainWindow>, track: Track) {
    let s = Rc::clone(state);
    let w = Rc::clone(window);
    glib::spawn_future_local(async move {
        let authed = s.client.session.is_authenticated().await;
        let cached_uid = (*s.client.session.user_id.read().await)
            .or_else(|| s.db.get_user_profile().ok().flatten().map(|u| u.id));
        let cached_owned: Vec<_> = if authed {
            s.db.get_cached_playlists()
                .unwrap_or_default()
                .into_iter()
                .filter(|pl| match cached_uid {
                    Some(uid) => pl.owner_id() == Some(uid),
                    None => true,
                })
                .collect()
        } else {
            Vec::new()
        };

        let s_add = Rc::clone(&s);
        let w_add = Rc::clone(&w);
        let track_id = track.id;
        let track_title = track.title.clone();

        let s_create = Rc::clone(&s);
        let w_create = Rc::clone(&w);

        let update_dialog_list = crate::ui::views::playlist::show_add_to_playlist_dialog(
            w.window(),
            &track,
            cached_owned,
            authed,
            authed,
            move |playlist_id, playlist_title| {
                let s_inner = Rc::clone(&s_add);
                let w_inner = Rc::clone(&w_add);
                let t_title = track_title.clone();
                let pl_title = playlist_title.clone();
                glib::spawn_future_local(async move {
                    match s_inner
                        .client
                        .add_track_to_playlist(playlist_id, track_id)
                        .await
                    {
                        Ok(_) => {
                            info!(
                                "Added '{}' (ID: {}) to playlist '{}' ({}) on SoundCloud",
                                t_title, track_id, pl_title, playlist_id
                            );
                            w_inner.show_toast(&format!("Added to '{}'", pl_title));
                            refresh_playlists_live(&s_inner, &w_inner).await;
                        }
                        Err(e) => {
                            warn!(
                                "Failed to add track {} to playlist {}: {}",
                                track_id, playlist_id, e
                            );
                            let msg = if e.to_string().contains("DataDome") {
                                "SoundCloud blocked playlist edit (anti-bot CAPTCHA). Edit on web/mobile; changes sync here.".to_string()
                            } else {
                                format!("Failed to add track to '{}'", pl_title)
                            };
                            w_inner.show_toast(&msg);
                        }
                    }
                });
            },
            move |payload| {
                let s_inner = Rc::clone(&s_create);
                let w_inner = Rc::clone(&w_create);
                glib::spawn_future_local(async move {
                    match s_inner.client.create_playlist(payload).await {
                        Ok(pl) => {
                            info!(
                                "Created playlist '{}' (ID: {}) with track on SoundCloud",
                                pl.title, pl.id
                            );
                            w_inner.show_toast(&format!("Created '{}' and added track", pl.title));
                            refresh_playlists_live(&s_inner, &w_inner).await;
                        }
                        Err(e) => {
                            warn!("Failed to create playlist with track: {}", e);
                            let msg = if e.to_string().contains("DataDome") {
                                "SoundCloud blocked playlist creation (anti-bot CAPTCHA). Create on web/mobile; changes sync here."
                            } else {
                                "Failed to create playlist on SoundCloud"
                            };
                            w_inner.show_toast(msg);
                        }
                    }
                });
            },
        );

        // Fetch fresh playlists in the background and update the open dialog list live
        if authed {
            match s.client.get_my_playlists(100).await {
                Ok(pls) => {
                    store_playlists(&s.db, &pls);
                    let live_uid = (*s.client.session.user_id.read().await)
                        .or_else(|| s.db.get_user_profile().ok().flatten().map(|u| u.id));
                    let owned: Vec<_> = pls
                        .items
                        .into_iter()
                        .filter(|pl| match live_uid {
                            Some(uid) => pl.owner_id() == Some(uid),
                            None => true,
                        })
                        .collect();
                    update_dialog_list(owned);
                }
                Err(e) => {
                    warn!(
                        "Could not refresh playlists for Add-to-Playlist dialog: {}",
                        e
                    );
                    let fallback_owned: Vec<_> =
                        s.db.get_cached_playlists()
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|pl| match cached_uid {
                                Some(uid) => pl.owner_id() == Some(uid),
                                None => true,
                            })
                            .collect();
                    update_dialog_list(fallback_owned);
                }
            }
        }
    });
}

async fn sync_user_data_internal(state: &Rc<AppState>, window: &Rc<MainWindow>) -> Result<()> {
    info!("Starting full two-way user library, playlist & stream sync...");
    window.settings_view.set_loading(true);
    window.settings_view.set_status(
        "Syncing personal likes, playlists, and stream from SoundCloud...",
        false,
    );

    // 1. Liked tracks (authoritative paginated sync)
    refresh_likes_live(state, window).await;

    // 2. Playlists (created + saved, cached locally)
    refresh_playlists_live(state, window).await;

    // 3. Refresh personalized genre tabs based on updated library and listening tastes
    refresh_personalized_genres(state, window);

    // 4. Refresh Home / Personal Stream now that OAuth session is verified
    let active_genre = window.stream_view.current_genre();
    refresh_stream_view(state, window, &active_genre).await;

    window.settings_view.set_loading(false);
    window
        .settings_view
        .set_status("Account data synchronized successfully.", false);
    Ok(())
}

fn handle_play_queue_internal(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    tracks: Vec<Track>,
    start_idx: usize,
) {
    if tracks.is_empty() {
        return;
    }
    let first_track = {
        let q_arc = state.audio.get_queue();
        let mut q = q_arc.lock().unwrap();
        q.set_queue(tracks, start_idx)
    };
    playback::refresh_queue(state, window);

    if let Some(track) = first_track {
        let s = Rc::clone(state);
        let w = Rc::clone(window);
        glib::spawn_future_local(async move {
            playback::play_track(&s, &w, track, 0).await;
        });
    }
}

/// Queues a track. With nothing to play yet it starts right away instead.
fn handle_add_to_up_next(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    track: Track,
    place: QueuePlace,
) {
    if state.current_track.borrow().is_none() {
        spawn_play(state, window, track, 0);
        return;
    }
    let message = {
        let queue = state.audio.get_queue();
        let mut queue = queue.lock().unwrap();
        match place {
            QueuePlace::Next => {
                queue.add_next(track);
                "Playing next"
            }
            QueuePlace::End => {
                queue.add_tail(track);
                "Added to the end of the queue"
            }
        }
    };
    playback::refresh_queue(state, window);
    window.show_toast(message);
}

pub(crate) fn refresh_bookmarks_ui(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    track_id: u64,
    fallback_dur: u64,
) {
    // While a track loads, the engine still knows only the previous one's duration
    let is_current = state.current_track.borrow().as_ref().map(|t| t.id) == Some(track_id);
    let dur = if is_current && !state.loading_track.get() {
        playback::current_duration_ms(state).max(fallback_dur)
    } else {
        fallback_dur
    };
    if let Ok(bms) = state.db.get_bookmarks(track_id) {
        if window.track_detail_view.current_track_id() == Some(track_id) {
            window.track_detail_view.set_bookmarks(bms.clone(), dur);
        }
        if state.current_track.borrow().as_ref().map(|t| t.id) == Some(track_id) {
            let markers: Vec<(f64, String, i64)> = bms
                .into_iter()
                .map(|b| {
                    let pct = if dur > 0 {
                        (b.timestamp_ms as f64 / dur as f64).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    (pct, b.note, b.id)
                })
                .collect();
            window.player_bar().waveform().set_bookmarks(markers);
        }
    }
}

fn show_track_detail_internal(state: &Rc<AppState>, window: &Rc<MainWindow>, mut track: Track) {
    let request = state.detail_request.begin();
    let s = Rc::clone(state);
    let w = Rc::clone(window);
    glib::spawn_future_local(async move {
        let is_stub = track
            .media
            .as_ref()
            .is_none_or(|m| m.transcodings.is_empty())
            || track.title == "SoundCloud Track";
        if is_stub && let Ok(full) = s.client.get_track(track.id).await {
            track = full;
        }
        if !s.detail_request.is_latest(request) {
            return;
        }
        let track_id = track.id;
        let dur = track.duration;
        let is_liked = track.user_favorite.unwrap_or(false) || s.db.is_track_liked(track_id);
        track.user_favorite = Some(is_liked);

        let view = &w.track_detail_view;
        let cached = playback::cached_waveform(&s, track_id);
        let needs_waveform = cached.is_none();
        let samples = cached.unwrap_or_else(|| {
            crate::api::waveform::generate_synthetic_waveform(
                track_id,
                crate::api::waveform::SYNTHETIC_POINTS,
            )
        });
        view.set_track(track.clone(), samples);
        if needs_waveform {
            playback::spawn_waveform_fetch(&s, &w, &track);
        }
        w.show_view("track_detail");
        s.history
            .borrow_mut()
            .visit(Place::Track(Box::new(track.clone())));
        playback::show_playing(
            &s,
            &w,
            s.audio.get_state() == crate::audio::PlaybackState::Playing || s.loading_track.get(),
        );

        if s.current_track.borrow().as_ref().map(|t| t.id) == Some(track_id) {
            view.update_position(
                playback::effective_position_ms(&s),
                playback::current_duration_ms(&s),
            );
        }
        if let Ok(bms) = s.db.get_bookmarks(track_id) {
            view.set_bookmarks(bms, dur);
        }
        view.set_stashed(s.db.is_track_stashed(track_id));
        load_comments(&s, &w, track_id, dur).await;
    });
}

/// Loads comments into the detail page if it still shows `track_id` when they arrive.
async fn load_comments(state: &AppState, window: &MainWindow, track_id: u64, duration_ms: u64) {
    let result = state.client.get_comments(track_id, 60).await;
    let view = &window.track_detail_view;
    if view.current_track_id() != Some(track_id) {
        return;
    }
    match result {
        Ok(comments) => view.set_comments(comments, duration_ms),
        Err(e) => {
            warn!("Could not fetch comments for track {}: {:#}", track_id, e);
            view.show_comments_message("Comments couldn't be loaded.");
        }
    }
}

fn show_artist_profile_internal(state: &Rc<AppState>, window: &Rc<MainWindow>, user_id: u64) {
    let request = state.artist_request.begin();
    let s = Rc::clone(state);
    let w = Rc::clone(window);
    // A track page that is still loading must not open over this one later
    state.detail_request.begin();
    w.show_view("artist_profile");
    state.history.borrow_mut().visit(Place::Artist(user_id));
    w.artist_profile_view.begin_loading();

    glib::spawn_future_local(async move {
        let view = &w.artist_profile_view;
        let (user, following, tracks) = tokio::join!(
            s.client.get_user_profile(user_id),
            s.client.is_following_user(user_id),
            s.client.get_user_top_tracks(user_id, 35),
        );
        if !s.artist_request.is_latest(request) {
            return;
        }
        match user {
            Ok(user) => {
                view.set_artist(&user);
                view.set_following(following);
                let mut tracks = tracks.unwrap_or_default();
                stamp_liked_tracks(&s.db, &mut tracks);
                view.set_tracks(tracks);
            }
            Err(e) => {
                warn!("Failed to load artist {}: {:#}", user_id, e);
                let (s, w) = (Rc::clone(&s), Rc::clone(&w));
                view.set_error(move || show_artist_profile_internal(&s, &w, user_id));
            }
        }
        view.set_loading(false);
    });
}

fn handle_track_like_internal(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    track: Track,
    liked: bool,
) {
    let client = state.client.clone();
    let db = state.db.clone();
    let track_id = track.id;
    let mut t = track;
    t.user_favorite = Some(liked);
    let _ = db.cache_track(&t, liked);
    let _ = db.set_track_liked(track_id, liked);

    let is_current = {
        let mut cur_guard = state.current_track.borrow_mut();
        if let Some(ref mut cur) = *cur_guard {
            if cur.id == track_id {
                cur.user_favorite = Some(liked);
                true
            } else {
                false
            }
        } else {
            false
        }
    };

    if is_current {
        window.player_bar().update_like_ui(liked);
        window.mini_player().set_liked(liked);
    }
    if window.track_detail_view.current_track_id() == Some(track_id) {
        window.track_detail_view.set_liked(liked);
    }

    // Defer rebuilding Library Likes rows until the current click handler finishes
    if window.library_view.current_tab() == crate::ui::views::LibraryTab::Likes {
        let w_lib = Rc::clone(window);
        let db_lib = db.clone();
        glib::idle_add_local_once(move || {
            if w_lib.library_view.current_tab() == crate::ui::views::LibraryTab::Likes
                && let Ok(tracks) = db_lib.get_liked_tracks()
            {
                w_lib.library_view.set_tracks(tracks);
            }
        });
    }

    let w_toast = Rc::clone(window);
    glib::spawn_future_local(async move {
        let synced = client.toggle_like(track_id, liked).await;
        let _ = match synced {
            Ok(()) => db.clear_like_pending(track_id),
            Err(_) => db.set_like_pending(track_id, liked),
        };
        if let Err(e) = synced {
            warn!(
                "Failed to sync like status ({}) for track {} to SoundCloud: {}",
                liked, track_id, e
            );
            if !client.session.is_authenticated().await {
                w_toast.show_toast("Sign in via Settings to sync likes with SoundCloud");
            } else if e.to_string().contains("DataDome") {
                w_toast.show_toast("SoundCloud blocked like sync (anti-bot CAPTCHA). Saved locally; like on web/mobile to sync.");
            } else {
                w_toast.show_toast("Saved locally, but failed to sync like to SoundCloud");
            }
        }
    });
}

fn handle_add_bookmark_quick(state: &Rc<AppState>, window: &Rc<MainWindow>, note: &str) {
    if let Some((track, pos)) = active_bookmark_target(state, window) {
        let _ = state.db.add_bookmark(track.id, pos, note);
        refresh_bookmarks_ui(state, window, track.id, track.duration);
    }
}

fn matches_shortcut_key(
    window: &gtk4::Window,
    key: gdk4::Key,
    keycode: u32,
    modifier: gdk4::ModifierType,
    lower: gdk4::Key,
    upper: gdk4::Key,
) -> bool {
    if modifier.intersects(
        gdk4::ModifierType::CONTROL_MASK
            | gdk4::ModifierType::ALT_MASK
            | gdk4::ModifierType::SUPER_MASK
            | gdk4::ModifierType::META_MASK,
    ) {
        return false;
    }

    if key == lower || key == upper {
        return true;
    }

    if let Some(mappings) = gtk4::prelude::WidgetExt::display(window).map_keycode(keycode) {
        return mappings
            .into_iter()
            .any(|(_kmap, mapped_key)| mapped_key == lower || mapped_key == upper);
    }

    false
}

fn active_bookmark_target(state: &AppState, window: &MainWindow) -> Option<(Track, u64)> {
    if let Some(ref current) = *state.current_track.borrow() {
        return Some((current.clone(), playback::effective_position_ms(state)));
    }
    if window.track_detail_view.widget().is_visible()
        && let Some(detail_track) = window.track_detail_view.current_track()
    {
        return Some((detail_track, window.track_detail_view.current_position_ms()));
    }
    None
}

fn handle_toggle_stash_internal(state: &Rc<AppState>, window: &Rc<MainWindow>, track: Track) {
    if state.db.is_track_stashed(track.id) {
        remove_download(state, window, track.id);
        window.show_toast("Download removed");
        return;
    }
    if !state.downloading.borrow_mut().insert(track.id) {
        window.show_toast("Already downloading this track");
        return;
    }

    let s = Rc::clone(state);
    let w = Rc::clone(window);
    glib::spawn_future_local(async move {
        w.show_toast(&format!("Downloading '{}'…", track.title));
        let result = download_track(&s, &track).await;
        s.downloading.borrow_mut().remove(&track.id);
        match result {
            Ok(()) => w.show_toast(&format!("'{}' is available offline", track.title)),
            Err(e) => {
                warn!("Download of track {} failed: {:#}", track.id, e);
                let reason = if is_network_error(&e) {
                    "Connection lost".to_string()
                } else {
                    e.to_string()
                };
                w.show_toast(&format!("Download failed: {}", reason));
            }
        }
        refresh_download_ui(&s, &w, track.id);
    });
}

/// Downloads a track into `<data_dir>/stash` and records it once the file is complete.
async fn download_track(state: &AppState, track: &Track) -> Result<()> {
    use anyhow::Context;

    let dir = crate::paths::data_dir().join("stash");
    tokio::fs::create_dir_all(&dir)
        .await
        .context("Could not create the downloads folder")?;
    let file = state
        .client
        .download_track(track, &dir.join(track.id.to_string()))
        .await?;
    let path = file
        .path
        .to_str()
        .context("The downloads folder path is not valid text")?;
    state.db.save_stashed_track(track, path, file.size)?;
    info!(
        "Downloaded track {} ({:.1} MB)",
        track.id,
        file.size as f64 / 1_048_576.0
    );
    Ok(())
}

fn remove_download(state: &AppState, window: &MainWindow, track_id: u64) {
    if let Some(path) = state.db.get_stashed_file_path(track_id)
        && let Err(e) = std::fs::remove_file(&path)
    {
        warn!("Could not delete {}: {}", path, e);
    }
    let _ = state.db.remove_stashed_track(track_id);
    refresh_download_ui(state, window, track_id);
}

/// Updates every place that shows whether `track_id` is downloaded.
fn refresh_download_ui(state: &AppState, window: &MainWindow, track_id: u64) {
    let stashed = state.db.is_track_stashed(track_id);
    if state.current_track.borrow().as_ref().map(|t| t.id) == Some(track_id) {
        window.player_bar().set_stashed(stashed);
    }
    if window.track_detail_view.current_track_id() == Some(track_id) {
        window.track_detail_view.set_stashed(stashed);
    }
    refresh_playlist_download(state, window);
    if window.library_view.current_tab() == crate::ui::views::LibraryTab::Stash
        && let Ok(items) = state.db.get_stashed_tracks()
    {
        window.library_view.set_stashed_tracks(items);
    }
}

/// Further pages of a search, or of an artist's tracks, that may contain nothing new.
const MAX_EMPTY_PAGES: usize = 3;

async fn load_more_results(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    page: String,
    query: String,
    filter: crate::models::search::SearchFilter,
) {
    let view = &window.search_view;
    view.set_loading(true);
    let mut address = page.clone();
    for _ in 0..MAX_EMPTY_PAGES {
        let result = state.client.search_page(&address, filter).await;
        if view.current_query() != query || view.current_filter() != filter {
            return; // The new search controls the spinner now
        }
        match result {
            Ok(mut results) => {
                if results.collection.is_empty()
                    && let Some(ref next) = results.next_href
                {
                    address = next.clone();
                    continue;
                }
                let liked_ids = state.db.get_liked_track_ids();
                for item in &mut results.collection {
                    if let crate::models::search::SearchResultItem::Track(t) = item
                        && liked_ids.contains(&t.id)
                    {
                        t.user_favorite = Some(true);
                    }
                }
                view.append_results(&page, results);
                view.set_loading(false);
                return;
            }
            Err(e) => {
                warn!("Could not load more results: {:#}", e);
                window.show_toast("Couldn't load more results");
                break;
            }
        }
    }
    view.stop_loading_more();
    view.set_loading(false);
}

async fn load_more_artist_tracks(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    artist: u64,
    page: Option<String>,
) {
    let view = &window.artist_profile_view;
    view.set_loading(true);
    let mut page = page;
    for _ in 0..MAX_EMPTY_PAGES {
        let result = state
            .client
            .get_user_tracks_page(artist, page.as_deref())
            .await;
        if view.current_artist_id() != Some(artist) {
            return;
        }
        match result {
            Ok((mut tracks, next)) => {
                stamp_liked_tracks(&state.db, &mut tracks);
                if view.append_tracks(tracks, next.clone()) > 0 || next.is_none() {
                    break;
                }
                page = next; // All of these were among the popular tracks already
            }
            Err(e) => {
                warn!("Could not load more tracks of {}: {:#}", artist, e);
                window.show_toast("Couldn't load more tracks");
                break;
            }
        }
    }
    view.set_loading(false);
}

/// Saves a playlist's new order. Orders made while one is being saved are combined, so an older one
/// can never arrive last.
fn save_playlist_order(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    playlist_id: u64,
    track_ids: Vec<u64>,
) {
    state
        .pending_orders
        .borrow_mut()
        .insert(playlist_id, track_ids);
    if !state.saving_orders.borrow_mut().insert(playlist_id) {
        return;
    }
    let (state, window) = (Rc::clone(state), Rc::clone(window));
    glib::spawn_future_local(async move {
        loop {
            let next = state.pending_orders.borrow_mut().remove(&playlist_id);
            let Some(track_ids) = next else { break };
            if let Err(e) = state.client.reorder_playlist(playlist_id, track_ids).await {
                warn!("Could not reorder playlist {}: {:#}", playlist_id, e);
                state.pending_orders.borrow_mut().remove(&playlist_id);
                window.show_toast("SoundCloud didn't save the new order");
                reload_playlist(&state, &window, playlist_id).await;
            }
        }
        state.saving_orders.borrow_mut().remove(&playlist_id);
    });
}

/// Updates the download button of the open playlist.
fn refresh_playlist_download(state: &AppState, window: &MainWindow) {
    use crate::ui::views::PlaylistDownload;

    let view = &window.library_view.playlist_view;
    let Some(playlist_id) = view.current_detail_playlist_id() else {
        return;
    };
    let job = state.playlist_downloads.borrow().get(&playlist_id).copied();
    let tracks = view.current_detail_tracks();
    view.show_download(if let Some(job) = job {
        PlaylistDownload::Running {
            done: job.done,
            total: job.total,
        }
    } else {
        let stashed = state.db.stashed_track_ids();
        if !tracks.is_empty() && tracks.iter().all(|id| stashed.contains(id)) {
            PlaylistDownload::Complete
        } else {
            PlaylistDownload::Available
        }
    });
}

/// Failures in a row after which a playlist download gives up, e.g. because the disk is full.
const MAX_FAILED_DOWNLOADS: usize = 5;

/// Downloads every track of a playlist one after another, or stops doing so.
fn toggle_playlist_download(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    playlist: crate::models::playlist::Playlist,
) {
    let id = playlist.id;
    if state.playlist_downloads.borrow_mut().remove(&id).is_some() {
        window.show_toast("Download stopped. Finished tracks are kept.");
        refresh_playlist_download(state, window);
        return;
    }
    let stashed = state.db.stashed_track_ids();
    let missing: Vec<Track> = playlist
        .tracks
        .into_iter()
        .filter(|t| !stashed.contains(&t.id))
        .collect();
    if missing.is_empty() {
        return;
    }
    let total = missing.len();
    let run = state.download_runs.begin();
    let job = PlaylistJob {
        run,
        done: 0,
        total,
    };
    state.playlist_downloads.borrow_mut().insert(id, job);
    refresh_playlist_download(state, window);

    let (state, window) = (Rc::clone(state), Rc::clone(window));
    glib::spawn_future_local(async move {
        let is_running = || {
            let jobs = state.playlist_downloads.borrow();
            jobs.get(&id).is_some_and(|job| job.run == run)
        };
        let (mut saved, mut failed, mut failed_in_a_row) = (0, 0, 0);
        let mut problem = None;
        for track in missing {
            if !is_running() {
                return; // Stopped by the user
            }
            // Skips a track that is being downloaded on its own
            if state.downloading.borrow_mut().insert(track.id) {
                let result = download_track(&state, &track).await;
                state.downloading.borrow_mut().remove(&track.id);
                match result {
                    Ok(()) => {
                        saved += 1;
                        failed_in_a_row = 0;
                    }
                    Err(e) => {
                        warn!("Download of track {} failed: {:#}", track.id, e);
                        failed += 1;
                        failed_in_a_row += 1;
                        if is_network_error(&e) {
                            problem = Some("Connection lost".to_string());
                        } else if failed_in_a_row >= MAX_FAILED_DOWNLOADS {
                            problem = Some(e.to_string());
                        }
                    }
                }
            }
            if is_running()
                && let Some(job) = state.playlist_downloads.borrow_mut().get_mut(&id)
            {
                job.done += 1;
            }
            refresh_download_ui(&state, &window, track.id);
            if problem.is_some() {
                break;
            }
        }
        if !is_running() {
            return;
        }
        state.playlist_downloads.borrow_mut().remove(&id);
        refresh_playlist_download(&state, &window);
        window.show_toast(&match problem {
            Some(reason) => format!("Download stopped after {saved} of {total}: {reason}"),
            None if failed > 0 => format!("{saved} downloaded, {failed} not available"),
            None => format!("'{}' is available offline", playlist.title),
        });
    });
}
