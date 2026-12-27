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
    if let Some(ref track) = *state.current_track.borrow() {
        let _ = state
            .db
            .save_playback_state(track, effective_position_ms(state));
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
    }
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
        let Some(track) = next else { break };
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
    let req_id = state.play_request_counter.fetch_add(1, Ordering::SeqCst) + 1;
    // A leftover resume position belongs to whichever track was current before this request
    state.pending_resume_pos.borrow_mut().take();
    state.loading_track.set(true);
    let outcome = load_and_play(state, window, track, start_ms, req_id).await;
    if is_latest(state, req_id) {
        state.loading_track.set(false);
    }
    outcome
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

    // Stubs lack transcodings; a downloaded track doesn't need them
    let is_stub = track
        .media
        .as_ref()
        .is_none_or(|m| m.transcodings.is_empty())
        || track.title == "SoundCloud Track";
    if is_stub
        && local_file.is_none()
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
    window.mini_player().set_track(&track, samples);
    window.set_now_playing(Some(track.id));
    window.follow_artwork(track.thumbnail_url());
    show_position(window, Some(track.id), start_ms, track.duration);
    show_playing(state, window, true);
    window.player_bar().set_stashed(local_file.is_some());
    crate::app::refresh_bookmarks_ui(state, window, track.id, track.duration);

    let stream = match local_file {
        // A plain path works on every platform; a file:// URL would need percent-encoding
        Some(path) => Ok(path),
        None => state.client.get_stream_url(&track).await,
    };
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

    let (current, items) = {
        let queue = state.audio.get_queue();
        let queue = queue.lock().unwrap();
        (queue.current.clone(), queue.items.clone())
    };
    window.player_bar().update_queue(current.as_ref(), &items);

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
    fn seeks_never_land_on_the_exact_end() {
        assert_eq!(clamp_seek(30_000, 30_000), 29_250);
        assert_eq!(clamp_seek(99_000, 30_000), 29_250);
        assert_eq!(clamp_seek(0, 30_000), 0);
        assert_eq!(clamp_seek(12_345, 30_000), 12_345);
        assert_eq!(clamp_seek(500, 600), 0);
        assert_eq!(clamp_seek(5_000, 0), 5_000);
    }
}
