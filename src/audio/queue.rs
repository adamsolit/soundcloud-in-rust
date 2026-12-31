use crate::audio::types::RepeatMode;
use crate::models::track::Track;

/// Tracks kept for the Previous button.
const MAX_HISTORY: usize = 200;

#[derive(Debug, Clone, Default)]
pub struct PlaybackQueue {
    pub current: Option<Track>,
    pub items: Vec<Track>,
    pub original_pool: Vec<Track>,
    pub history: Vec<Track>,
    pub shuffle: bool,
    pub repeat_mode: RepeatMode,
}

impl PlaybackQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_queue(&mut self, tracks: Vec<Track>, start_idx: usize) -> Option<Track> {
        if tracks.is_empty() {
            self.current = None;
            self.items.clear();
            self.original_pool.clear();
            return None;
        }

        self.original_pool = tracks.clone();
        let idx = start_idx.min(tracks.len() - 1);
        let current = tracks[idx].clone();

        let remaining: Vec<Track> = if self.shuffle {
            let mut rem: Vec<Track> = tracks
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != idx)
                .map(|(_, t)| t.clone())
                .collect();
            if rem.len() > 1 {
                fastrand::shuffle(&mut rem);
            }
            rem
        } else {
            tracks[idx + 1..].to_vec()
        };

        self.current = Some(current.clone());
        self.items = remaining;
        Some(current)
    }

    pub fn add_next(&mut self, track: Track) {
        self.items.insert(0, track);
    }

    pub fn add_tail(&mut self, track: Track) {
        self.items.push(track);
    }

    /// Automatically advances to next track upon track completion (respects RepeatMode::One).
    pub fn next_track(&mut self) -> Option<Track> {
        if self.repeat_mode == RepeatMode::One {
            return self.current.clone();
        }
        self.skip_next_track()
    }

    /// Explicitly skips to next track (bypasses RepeatMode::One on manual skip button click).
    ///
    /// Returns `None` at the end of the queue and leaves `current` untouched, so repeat modes and
    /// the "Now Playing" entry stay valid. With `RepeatMode::All` the whole original list restarts,
    /// including tracks that sit before the one playback started on.
    pub fn skip_next_track(&mut self) -> Option<Track> {
        if self.items.is_empty() {
            if self.repeat_mode != RepeatMode::All {
                return None;
            }
            self.items = if self.original_pool.is_empty() {
                self.current.iter().cloned().collect()
            } else {
                self.original_pool.clone()
            };
            if self.shuffle && self.items.len() > 1 {
                fastrand::shuffle(&mut self.items);
                // Avoid playing the same track twice in a row across the wrap-around
                let last_id = self.current.as_ref().map(|t| t.id);
                if self.items.first().map(|t| t.id) == last_id {
                    self.items.rotate_left(1);
                }
            }
            if self.items.is_empty() {
                return None;
            }
        }

        if let Some(curr) = self.current.take() {
            self.push_history(curr);
        }
        let next = self.items.remove(0);
        self.current = Some(next.clone());
        Some(next)
    }

    fn push_history(&mut self, track: Track) {
        self.history.push(track);
        if self.history.len() > MAX_HISTORY {
            self.history.remove(0);
        }
    }

    pub fn previous_track(&mut self) -> Option<Track> {
        if let Some(prev) = self.history.pop() {
            if let Some(curr) = self.current.take() {
                self.items.insert(0, curr);
            }
            self.current = Some(prev.clone());
            Some(prev)
        } else {
            self.current.clone()
        }
    }

    /// The track `next_track` will return, when that is already decided.
    pub fn peek_next(&self) -> Option<&Track> {
        match self.repeat_mode {
            RepeatMode::One => self.current.as_ref(),
            RepeatMode::All if self.items.is_empty() && !self.shuffle => self.original_pool.first(),
            _ => self.items.first(),
        }
    }

    /// Moves an upcoming track to another position.
    pub fn move_item(&mut self, from: usize, to: usize) {
        if from < self.items.len() && to < self.items.len() {
            let track = self.items.remove(from);
            self.items.insert(to, track);
        }
    }

    pub fn toggle_shuffle(&mut self) -> bool {
        self.set_shuffle(!self.shuffle)
    }

    pub fn set_shuffle(&mut self, enabled: bool) -> bool {
        self.shuffle = enabled;
        if self.shuffle {
            // Shuffle the remaining queue items
            if self.items.len() > 1 {
                fastrand::shuffle(&mut self.items);
            }
        } else {
            // Restore remaining queue items to their original sequential order in the playlist relative to current track
            if let Some(ref curr) = self.current {
                let pool_len = self.original_pool.len();
                if pool_len > 0 {
                    let curr_idx = self
                        .original_pool
                        .iter()
                        .position(|t| t.id == curr.id)
                        .unwrap_or(0);
                    let mut remaining = self.items.clone();
                    remaining.sort_by_key(|t| {
                        if let Some(idx) = self.original_pool.iter().position(|p| p.id == t.id) {
                            if idx > curr_idx {
                                idx - curr_idx
                            } else {
                                pool_len + idx - curr_idx
                            }
                        } else {
                            usize::MAX
                        }
                    });
                    self.items = remaining;
                }
            }
        }
        self.shuffle
    }

    pub fn cycle_repeat(&mut self) -> RepeatMode {
        self.repeat_mode = self.repeat_mode.next();
        self.repeat_mode
    }

    pub fn jump_to(&mut self, idx: usize) -> Option<Track> {
        if idx >= self.items.len() {
            return None;
        }
        if let Some(curr) = self.current.take() {
            self.push_history(curr);
        }
        for _ in 0..idx {
            if !self.items.is_empty() {
                let skipped = self.items.remove(0);
                self.push_history(skipped);
            }
        }
        let target = self.items.remove(0);
        self.current = Some(target.clone());
        Some(target)
    }

    pub fn remove_at(&mut self, idx: usize) -> Option<Track> {
        if idx < self.items.len() {
            Some(self.items.remove(idx))
        } else {
            None
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.original_pool.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u64) -> Track {
        serde_json::from_value(serde_json::json!({ "id": id, "title": "t" })).unwrap()
    }

    fn ids(q: &mut PlaybackQueue, n: usize) -> Vec<u64> {
        (0..n).map(|_| q.next_track().unwrap().id).collect()
    }

    #[test]
    fn repeat_all_wraps_to_tracks_before_the_start() {
        let mut q = PlaybackQueue::new();
        q.repeat_mode = RepeatMode::All;
        q.set_queue((0..5).map(track).collect(), 3);
        assert_eq!(ids(&mut q, 7), vec![4, 0, 1, 2, 3, 4, 0]);
    }

    #[test]
    fn repeat_all_with_a_single_track_keeps_playing_it() {
        let mut q = PlaybackQueue::new();
        q.repeat_mode = RepeatMode::All;
        q.current = Some(track(9));
        assert_eq!(ids(&mut q, 2), vec![9, 9]);
    }

    #[test]
    fn next_at_end_keeps_current_for_repeat_one() {
        let mut q = PlaybackQueue::new();
        q.set_queue(vec![track(1)], 0);
        assert!(q.skip_next_track().is_none());
        assert_eq!(q.current.as_ref().unwrap().id, 1);
        q.repeat_mode = RepeatMode::One;
        assert_eq!(q.next_track().unwrap().id, 1);
    }

    #[test]
    fn peek_matches_what_plays_next() {
        let mut q = PlaybackQueue::new();
        q.set_queue((0..3).map(track).collect(), 1);
        assert_eq!(q.peek_next().unwrap().id, 2);
        q.next_track();
        assert!(q.peek_next().is_none());
        q.repeat_mode = RepeatMode::All;
        assert_eq!(q.peek_next().unwrap().id, 0);
        q.repeat_mode = RepeatMode::One;
        assert_eq!(q.peek_next().unwrap().id, 2);
    }

    #[test]
    fn upcoming_tracks_can_be_moved() {
        let mut q = PlaybackQueue::new();
        q.set_queue((0..5).map(track).collect(), 0);
        q.move_item(0, 3);
        assert_eq!(ids(&mut q, 4), vec![2, 3, 4, 1]);
        q.move_item(7, 0); // Out of range: ignored
    }

    #[test]
    fn history_is_bounded() {
        let mut q = PlaybackQueue::new();
        q.set_queue((0..500).map(track).collect(), 0);
        ids(&mut q, 450);
        assert_eq!(q.history.len(), MAX_HISTORY);
        assert_eq!(q.previous_track().unwrap().id, 449);
    }
}
