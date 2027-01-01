//! Transport logic shared by every control surface (player bar, mini player, keyboard, MPRIS/SMTC).

use std::rc::Rc;
use std::sync::atomic::Ordering;
use tracing::{error, info, warn};

use crate::api::client::is_network_error;
use crate::api::waveform::{SYNTHETIC_POINTS, generate_synthetic_waveform};
use crate::app::{AppState, mpris_service, send_now_playing_notification};
use crate::audio::PlaybackState;
use crate::models::track::Track;
use crate::ui::window::MainWindow;

/// Seeks stop this far before the end, so a bookmark or click at the very end of a track plays its
/// last moment instead of instantly skipping to the next one.
const END_GUARD_MS: u64 = 750;
/// Setting: keep going with similar tracks when the queue ends.
pub const AUTOPLAY_SETTING: &str = "autoplay_related";
/// Tracks at least this long continue where they were left.
const LONG_TRACK_MS: u64 = 15 * 60 * 1000;
/// Leaving a long track before this point, or this close to its end, means starting it over.
const RESUME_AFTER_MS: u64 = 30 * 1000;
const FINISHED_WITHIN_MS: u64 = 60 * 1000;
/// The next track's stream is looked up this long before the current one ends.
const PREPARE_AHEAD_MS: u64 = 30 * 1000;
/// Stream addresses expire, so a prepared one is only used while it is fresh.
const PREPARED_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(150);
/// Similar tracks added when the queue runs out.
const RELATED_TRACKS: usize = 20;
/// Unplayable tracks auto-advance may skip in a row before giving up.
const MAX_AUTO_SKIPS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayOutcome {
    Started,
    /// A newer play request replaced this one.
    Superseded,
    /// This track can't be played; others might.
    Unplayable,
    /// No connection or no audio output: trying other tracks would not help.
    Unavailable,
}

/// The next track, looked up before the current one ends so there is no wait in between.
pub struct PreparedTrack {
    track: Track,
    url: String,
    at: std::time::Instant,
}

#[derive(Debug, PartialEq, Eq)]
enum Progress {
    /// Too short, or barely started: leave what is stored alone.
    Ignore,
    Remember,
    Finished,
}

fn progress_of(position_ms: u64, duration_ms: u64) -> Progress {
    if duration_ms < LONG_TRACK_MS || position_ms < RESUME_AFTER_MS {
        Progress::Ignore
    } else if position_ms + FINISHED_WITHIN_MS >= duration_ms {
        Progress::Finished
    } else {
        Progress::Remember
    }
}

pub fn clamp_seek(target_ms: u64, duration_ms: u64) -> u64 {
    if duration_ms == 0 {
        target_ms
    } else {
        target_ms.min(duration_ms.saturating_sub(END_GUARD_MS))
    }
}

/// Current position, or the one playback will resume from when nothing is loaded yet.
pub fn effective_position_ms(state: &AppState) -> u64 {
    if let Some(pos) = *state.pending_resume_pos.borrow() {
        pos
    } else if state.audio.is_loaded() {
        state.audio.get_position_ms()
    } else {
        0
    }
}

/// Persists the current track and position for the next launch.
pub fn save_position(state: &AppState) {
    if state.loading_track.get() {
        return; // The engine still reports the previous track's position
    }
    let Some(track) = state.current_track.borrow().clone() else {
        return;
    };
    let position = effective_position_ms(state);
    let _ = state.db.save_playback_state(&track, position);
    let _ = match progress_of(position, current_duration_ms(state)) {
        Progress::Ignore => Ok(()),
        Progress::Remember => state.db.save_track_position(track.id, position),
        Progress::Finished => state.db.forget_track_position(track.id),
    };
}

/// Shows the queue as it is now and stores it for the next launch.
pub fn refresh_queue(state: &Rc<AppState>, window: &MainWindow) {
    let (current, items) = {
        let queue = state.audio.get_queue();
        let queue = queue.lock().unwrap();
        (queue.current.clone(), queue.items.clone())
    };
    window.player_bar().update_queue(current.as_ref(), &items);

    // Several changes in a row are stored once
    let change = state.queue_save.begin();
    let state = Rc::clone(state);
    glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
        if state.queue_save.is_latest(change) {
            let (db, queue) = (state.db.clone(), state.audio.get_queue());
            glib::spawn_future_local(async move {
                let _ = tokio::task::spawn_blocking(move || save_queue(&db, &queue)).await;
            });
        }
    });
}

pub fn save_queue(
    db: &crate::db::Database,
    queue: &std::sync::Mutex<crate::audio::queue::PlaybackQueue>,
) {
    let (items, pool) = {
        let queue = queue.lock().unwrap();
        (queue.items.clone(), queue.original_pool.clone())
    };
    if let Err(e) = db.save_queue(&items, &pool) {
        warn!("Could not store the queue: {:#}", e);
    }
}

pub fn show_playing(state: &AppState, window: &MainWindow, playing: bool) {
    window.player_bar().update_playback_state(playing);
    window.mini_player().update_playback_state(playing);
    let detail_id = window.track_detail_view.current_track_id();
    let is_shown =
        detail_id.is_some() && detail_id == state.current_track.borrow().as_ref().map(|t| t.id);
    window.track_detail_view.set_playing(playing && is_shown);
}

/// Shows a position on every surface that displays `track_id`.
pub fn show_position(window: &MainWindow, track_id: Option<u64>, pos_ms: u64, dur_ms: u64) {
    window.player_bar().update_position(pos_ms, dur_ms);
    window.mini_player().update_position(pos_ms, dur_ms);
    if track_id.is_some() && window.track_detail_view.current_track_id() == track_id {
        window.track_detail_view.update_position(pos_ms, dur_ms);
    }
}

/// Starts the current track if the engine has nothing loaded (fresh launch, stopped, or failed).
/// Returns `false` when a loaded track can simply be paused/resumed.
fn start_if_needed(state: &Rc<AppState>, window: &Rc<MainWindow>) -> bool {
    if state.loading_track.get() {
        return true;
    }
    let needs_stream = !state.audio.is_loaded()
        || state.audio.get_state() == PlaybackState::Stopped
        || state.pending_resume_pos.borrow().is_some();
    if !needs_stream {
        return false;
    }
    let track = state.current_track.borrow().clone();
    if let Some(track) = track {
        let resume_at = state.pending_resume_pos.borrow_mut().take().unwrap_or(0);
        spawn_play(state, window, track, resume_at);
    }
    true
}

// Discord and MPRIS are updated by the engine's StateChanged event, whoever triggered it.

pub fn toggle_play_pause(state: &Rc<AppState>, window: &Rc<MainWindow>) {
    if start_if_needed(state, window) {
        return;
    }
    state.audio.toggle_play_pause();
    let playing = state.audio.get_state() == PlaybackState::Playing;
    show_playing(state, window, playing);
    if !playing {
        save_position(state);
    }
}

pub fn play(state: &Rc<AppState>, window: &Rc<MainWindow>) {
    if !start_if_needed(state, window) && state.audio.get_state() != PlaybackState::Playing {
        state.audio.resume();
        show_playing(state, window, true);
    }
}

pub fn pause(state: &Rc<AppState>, window: &Rc<MainWindow>) {
    if state.audio.get_state() == PlaybackState::Playing {
        state.audio.pause();
        show_playing(state, window, false);
        save_position(state);
    }
}

pub fn skip(state: &Rc<AppState>, window: &Rc<MainWindow>, forward: bool) {
    let track = {
        let queue = state.audio.get_queue();
        let mut queue = queue.lock().unwrap();
        if forward {
            queue.skip_next_track()
        } else {
            queue.previous_track()
        }
    };
    if let Some(track) = track {
        spawn_play(state, window, track, 0);
    } else if forward {
        let (state, window) = (Rc::clone(state), Rc::clone(window));
        glib::spawn_future_local(async move {
            if extend_with_related(&state, &window).await {
                advance_queue(&state, &window).await;
            }
        });
    }
}

/// Fills an ended queue with tracks similar to the last one, when the user turned that on.
async fn extend_with_related(state: &Rc<AppState>, window: &Rc<MainWindow>) -> bool {
    if !state.db.get_bool_setting(AUTOPLAY_SETTING, false) {
        return false;
    }
    let Some(seed) = state.current_track.borrow().as_ref().map(|t| t.id) else {
        return false;
    };
    let request = state.play_request_counter.load(Ordering::SeqCst);
    let related = match state.client.get_related_tracks(seed, RELATED_TRACKS).await {
        Ok(tracks) => tracks,
        Err(e) => {
            warn!("No similar tracks for {}: {:#}", seed, e);
            return false;
        }
    };
    // The user picked something else, or queued a track, while this was loading
    if !is_latest(state, request) {
        return false;
    }
    let added = {
        let queue = state.audio.get_queue();
        let mut queue = queue.lock().unwrap();
        let queue = &mut *queue;
        if !queue.items.is_empty() {
            return true;
        }
        let fresh: Vec<Track> = related
            .into_iter()
            .filter(|t| t.id != seed && !queue.history.iter().any(|played| played.id == t.id))
            .collect();
        queue.items.extend(fresh);
        !queue.items.is_empty()
    };
    if added {
        refresh_queue(state, window);
        window.show_toast("Playing similar tracks");
    }
    added
}

/// Looks up the next track's stream shortly before the current one ends.
pub fn prepare_next(state: &Rc<AppState>, position_ms: u64, duration_ms: u64) {
    if duration_ms == 0 || position_ms + PREPARE_AHEAD_MS < duration_ms {
        return;
    }
    let next = {
        let queue = state.audio.get_queue();
        let queue = queue.lock().unwrap();
        let next = queue.peek_next();
        if next.map(|t| t.id) == state.preparing.get() {
            return; // Already done, or nothing follows
        }
        next.cloned()
    };
    state.preparing.set(next.as_ref().map(|t| t.id));
    let Some(mut track) = next else { return };
    if state.db.is_track_stashed(track.id) {
        return; // Downloaded tracks start at once anyway
    }
    let state = Rc::clone(state);
    glib::spawn_future_local(async move {
        if is_stub(&track)
            && let Ok(full) = state.client.get_track(track.id).await
        {
            track = full;
        }
        if let Ok(url) = state.client.get_stream_url(&track).await
            && state.preparing.get() == Some(track.id)
        {
            *state.prepared.borrow_mut() = Some(PreparedTrack {
                track,
                url,
                at: std::time::Instant::now(),
            });
        }
    });
}

/// Stubs lack the stream list; a downloaded track doesn't need it.
fn is_stub(track: &Track) -> bool {
    track
        .media
        .as_ref()
        .is_none_or(|m| m.transcodings.is_empty())
        || track.title == "SoundCloud Track"
}

pub fn current_duration_ms(state: &AppState) -> u64 {
    let listed = state
        .current_track
        .borrow()
        .as_ref()
        .map_or(0, |t| t.duration);
    if state.audio.is_loaded() && state.pending_resume_pos.borrow().is_none() {
        match state.audio.get_duration_ms() {
            0 => listed,
            actual => actual,
        }
    } else {
        listed
    }
}

/// Seeks the current track, starting it at that point if it isn't loaded yet.
pub fn seek_to(state: &Rc<AppState>, window: &Rc<MainWindow>, target_ms: u64) {
    let Some(track) = state.current_track.borrow().clone() else {
        return;
    };
    let track_id = Some(track.id);
    let dur = current_duration_ms(state);
    let target_ms = clamp_seek(target_ms, dur);
    show_position(window, track_id, target_ms, dur);
    if target_ms < RESUME_AFTER_MS {
        // Going back to the start on purpose
        let _ = state.db.forget_track_position(track.id);
    }

    if !state.audio.is_loaded() || state.pending_resume_pos.borrow().is_some() {
        spawn_play(state, window, track, target_ms);
        return;
    }

    let _ = state.audio.seek(target_ms);
    state.last_position.set(target_ms);
    let playing = state.audio.get_state() == PlaybackState::Playing;
    state.discord.update(Some(track), playing, target_ms);
    if let Some(m) = mpris_service(&state.mpris) {
        glib::spawn_future_local(async move {
            m.emit_seeked(target_ms * 1000).await;
        });
    }
}

pub fn seek_to_fraction(state: &Rc<AppState>, window: &Rc<MainWindow>, fraction: f64) {
    let dur = current_duration_ms(state);
    if dur > 0 {
        seek_to(
            state,
            window,
            (fraction.clamp(0.0, 1.0) * dur as f64) as u64,
        );
    }
}

pub fn seek_by(state: &Rc<AppState>, window: &Rc<MainWindow>, offset_ms: i64) {
    let target = effective_position_ms(state).saturating_add_signed(offset_ms);
    seek_to(state, window, target);
}

/// Jumps to a timestamp of `track`, switching to that track first if another one is playing.
pub fn jump_to_track_position(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    track: Track,
    target_ms: u64,
    resume_if_paused: bool,
) {
    let is_current = state.current_track.borrow().as_ref().map(|t| t.id) == Some(track.id);
    if !is_current {
        spawn_play(
            state,
            window,
            track.clone(),
            clamp_seek(target_ms, track.duration),
        );
        return;
    }
    seek_to(state, window, target_ms);
    if resume_if_paused && state.audio.get_state() == PlaybackState::Paused {
        state.audio.resume();
        show_playing(state, window, true);
    }
}

pub fn spawn_play(state: &Rc<AppState>, window: &Rc<MainWindow>, track: Track, start_ms: u64) {
    let state = Rc::clone(state);
    let window = Rc::clone(window);
    glib::spawn_future_local(async move {
        play_track(&state, &window, track, start_ms).await;
    });
}

/// Plays the next queued track, stepping over tracks that can't be streamed so one unavailable
/// item doesn't end the whole queue.
pub async fn advance_queue(state: &Rc<AppState>, window: &Rc<MainWindow>) {
    for _ in 0..=MAX_AUTO_SKIPS {
        let next = {
            let queue = state.audio.get_queue();
            let mut queue = queue.lock().unwrap();
            // Repeat One would retry the same unplayable track forever, so it only applies once
            queue.next_track()
        };
        let track = match next {
            Some(track) => track,
            None if extend_with_related(state, window).await => continue,
            None => break,
        };
        match play_track(state, window, track, 0).await {
            PlayOutcome::Unplayable
                if state.audio.get_queue().lock().unwrap().repeat_mode
                    != crate::audio::types::RepeatMode::One => {}
            _ => return,
        }
    }
    show_playing(state, window, false);
}

pub async fn play_track(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    track: Track,
    start_ms: u64,
) -> PlayOutcome {
    save_position(state); // Of the track being left
    let resume_at = if start_ms == 0 {
        state.db.track_position(track.id)
    } else {
        None
    };
    let track_id = track.id;
    let req_id = state.play_request_counter.fetch_add(1, Ordering::SeqCst) + 1;
    // A leftover resume position belongs to whichever track was current before this request
    state.pending_resume_pos.borrow_mut().take();
    state.loading_track.set(true);
    let start_ms = resume_at.unwrap_or(start_ms);
    let outcome = load_and_play(state, window, track, start_ms, req_id).await;
    if is_latest(state, req_id) {
        state.loading_track.set(false);
        if resume_at.is_some() && outcome == PlayOutcome::Started {
            offer_start_over(state, window, track_id, start_ms);
        }
    }
    outcome
}

fn offer_start_over(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    track_id: u64,
    position_ms: u64,
) {
    let message = format!(
        "Continuing from {}",
        crate::models::track::format_milliseconds(position_ms)
    );
    let (state, weak) = (Rc::clone(state), Rc::downgrade(window));
    window.show_brief_action_toast(&message, "Start over", move || {
        let is_current = state.current_track.borrow().as_ref().map(|t| t.id) == Some(track_id);
        if is_current && let Some(window) = weak.upgrade() {
            seek_to(&state, &window, 0);
        }
    });
}

fn is_latest(state: &AppState, req_id: u64) -> bool {
    state.play_request_counter.load(Ordering::SeqCst) == req_id
}

async fn load_and_play(
    state: &Rc<AppState>,
    window: &Rc<MainWindow>,
    mut track: Track,
    start_ms: u64,
    req_id: u64,
) -> PlayOutcome {
    info!(
        "Preparing to stream track: {} (ID: {}) [req: {}] (seek: {}ms)",
        track.title, track.id, req_id, start_ms
    );
    let local_file = state.db.get_stashed_file_path(track.id);

    state.preparing.set(None);
    let mut prepared_url = None;
    if let Some(prepared) = state.prepared.borrow_mut().take()
        && prepared.track.id == track.id
        && prepared.at.elapsed() < PREPARED_MAX_AGE
    {
        track = prepared.track;
        prepared_url = Some(prepared.url);
    }
    if local_file.is_none()
        && is_stub(&track)
        && let Ok(full) = state.client.get_track(track.id).await
    {
        track = full;
    }
    if !is_latest(state, req_id) {
        return PlayOutcome::Superseded;
    }

    // From here on everything on screen belongs to the new track, so the old audio must stop too
    state.audio.halt_for_switch();
    state.last_position.set(start_ms);
    let is_liked = track.user_favorite.unwrap_or(false) || state.db.is_track_liked(track.id);
    track.user_favorite = Some(is_liked);
    *state.current_track.borrow_mut() = Some(track.clone());

    let samples = cached_waveform(state, track.id).unwrap_or_else(|| {
        spawn_waveform_fetch(state, window, &track);
        generate_synthetic_waveform(track.id, SYNTHETIC_POINTS)
    });
    window.player_bar().set_track(&track, samples.clone());
    window.refresh_cover();
    window.mini_player().set_track(&track, samples);
    window.set_now_playing(Some(track.id));
    show_position(window, Some(track.id), start_ms, track.duration);
    show_playing(state, window, true);
    window.player_bar().set_stashed(local_file.is_some());
    crate::app::refresh_bookmarks_ui(state, window, track.id, track.duration);

    let stream = match local_file {
        // A plain path works on every platform; a file:// URL would need percent-encoding
        Some(path) => Ok(path),
        None => match prepared_url {
            Some(url) => Ok(url),
            None => state.client.get_stream_url(&track).await,
        },
    };
    if !state.audio.has_started() {
        // Right after launch. The window stays usable meanwhile
        let audio = std::sync::Arc::clone(&state.audio);
        let _ = tokio::task::spawn_blocking(move || audio.wait_until_started()).await;
    }
    if !is_latest(state, req_id) {
        return PlayOutcome::Superseded;
    }

    let outcome = match stream {
        Ok(uri) => match state.audio.play_stream(&uri, track.clone(), start_ms) {
            Ok(()) => PlayOutcome::Started,
            Err(e) => {
                error!("Audio engine error playing stream: {:#}", e);
                window.show_toast("Can't play audio. Check that mpv is installed and working.");
                PlayOutcome::Unavailable
            }
        },
        Err(e) => {
            error!("Could not resolve stream for track {}: {:#}", track.id, e);
            if is_network_error(&e) {
                window.show_toast("Can't reach SoundCloud. Check your connection.");
                PlayOutcome::Unavailable
            } else {
                window.show_toast(&format!("'{}' isn't available to stream", track.title));
                PlayOutcome::Unplayable
            }
        }
    };

    if outcome != PlayOutcome::Started {
        // Keep the place, so pressing Play retries from here
        if start_ms > 0 {
            *state.pending_resume_pos.borrow_mut() = Some(start_ms);
        }
        state.discord.clear();
        show_playing(state, window, false);
        if let Some(m) = mpris_service(&state.mpris) {
            m.update_status(crate::mpris::PlaybackStatus::Stopped).await;
        }
        return outcome;
    }

    let _ = state.db.cache_track(&track, false);
    let _ = state.db.record_playback(track.id);
    let _ = state.db.save_playback_state(&track, start_ms);
    state.discord.update(Some(track.clone()), true, start_ms);
    send_now_playing_notification(state, window, &track);

    refresh_queue(state, window);
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    crate::app::update_tray_text(state);

    if let Some(m) = mpris_service(&state.mpris) {
        m.handler.set_position_micros(start_ms * 1000);
        m.update_metadata(Some(&track)).await;
        m.update_status(crate::mpris::PlaybackStatus::Playing).await;
        m.emit_seeked(start_ms * 1000).await;
    }
    outcome
}

/// Playback died mid-track (connection lost, mpv crashed): keep the position so Play continues.
pub fn handle_playback_failure(state: &Rc<AppState>, window: &Rc<MainWindow>, reason: &str) {
    if state.loading_track.get() {
        return;
    }
    warn!("Playback stopped unexpectedly: {}", reason);
    let pos = state.last_position.get();
    if pos > 0 {
        *state.pending_resume_pos.borrow_mut() = Some(pos);
    }
    save_position(state);
    window.show_toast("Playback was interrupted. Press Play to continue.");
}

/// Real waveform from the local cache. Placeholders stored by earlier versions are ignored.
pub fn cached_waveform(state: &AppState, track_id: u64) -> Option<Vec<f32>> {
    state
        .db
        .get_cached_waveform(track_id)
        .ok()
        .flatten()
        .filter(|samples| samples.len() > SYNTHETIC_POINTS)
}

/// Fetches and stores the real waveform, then swaps it in wherever the track is still shown.
pub fn spawn_waveform_fetch(state: &Rc<AppState>, window: &Rc<MainWindow>, track: &Track) {
    let state = Rc::clone(state);
    let window = Rc::clone(window);
    let track = track.clone();
    glib::spawn_future_local(async move {
        let Some(samples) = state.client.get_waveform_samples(&track).await else {
            return;
        };
        let _ = state.db.save_cached_waveform(track.id, &samples);
        if state.current_track.borrow().as_ref().map(|t| t.id) == Some(track.id) {
            window.player_bar().waveform().set_samples(samples.clone());
            window.mini_player().waveform().set_samples(samples.clone());
        }
        if window.track_detail_view.current_track_id() == Some(track.id) {
            window.track_detail_view.waveform().set_samples(samples);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_long_tracks_are_continued() {
        let minutes = |m: u64| m * 60_000;
        assert_eq!(progress_of(minutes(2), minutes(4)), Progress::Ignore);
        assert_eq!(progress_of(10_000, minutes(60)), Progress::Ignore);
        assert_eq!(progress_of(minutes(20), minutes(60)), Progress::Remember);
        assert_eq!(
            progress_of(minutes(60) - 5_000, minutes(60)),
            Progress::Finished
        );
    }

    #[test]
    fn seeks_never_land_on_the_exact_end() {
        assert_eq!(clamp_seek(30_000, 30_000), 29_250);
        assert_eq!(clamp_seek(99_000, 30_000), 29_250);
        assert_eq!(clamp_seek(0, 30_000), 0);
        assert_eq!(clamp_seek(12_345, 30_000), 12_345);
        assert_eq!(clamp_seek(500, 600), 0);
        assert_eq!(clamp_seek(5_000, 0), 5_000);
    }
}
