use std::cell::Cell;
use std::time::{Duration, Instant};

/// Length of the volume fade before a timed sleep pauses playback.
const FADE: Duration = Duration::from_secs(20);

/// What the UI/audio layer should do for the current tick of the sleep timer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SleepTick {
    Idle,
    /// Playback pauses when the current track ends.
    AtTrackEnd,
    /// Counting down; `volume` is set while the final fade-out is running.
    Running {
        remaining_secs: u64,
        volume: Option<f64>,
    },
    /// Timer reached zero: pause, then restore this volume.
    Expired {
        restore_volume: f64,
    },
}

/// Sleep timer state. Uses `Cell` throughout so expiry can never hit a `RefCell` double borrow.
#[derive(Debug, Default)]
pub struct SleepTimer {
    deadline: Cell<Option<Instant>>,
    at_track_end: Cell<bool>,
    base_volume: Cell<f64>,
    fading: Cell<bool>,
}

impl SleepTimer {
    /// Starts a countdown. Returns a volume to restore if a previous fade was interrupted.
    pub fn start(&self, now: Instant, duration: Duration, current_volume: f64) -> Option<f64> {
        let restore = self.cancel();
        self.base_volume.set(restore.unwrap_or(current_volume));
        self.deadline.set(Some(now + duration));
        restore
    }

    /// Pauses at the end of the current track. Returns a volume to restore, if any.
    pub fn start_at_track_end(&self) -> Option<f64> {
        let restore = self.cancel();
        self.at_track_end.set(true);
        restore
    }

    /// Turns the timer off. Returns a volume to restore if a fade was in progress.
    pub fn cancel(&self) -> Option<f64> {
        self.deadline.set(None);
        self.at_track_end.set(false);
        self.fading.replace(false).then(|| self.base_volume.get())
    }

    /// Keeps a volume the user picks while the timer runs as the one to restore afterwards.
    pub fn user_changed_volume(&self, volume: f64) {
        self.base_volume.set(volume);
    }

    /// Consumes a pending "end of track" request.
    pub fn take_track_end(&self) -> bool {
        self.at_track_end.replace(false)
    }

    pub fn tick(&self, now: Instant) -> SleepTick {
        let Some(deadline) = self.deadline.get() else {
            return if self.at_track_end.get() {
                SleepTick::AtTrackEnd
            } else {
                SleepTick::Idle
            };
        };
        let base = self.base_volume.get();
        if now >= deadline {
            self.cancel();
            return SleepTick::Expired {
                restore_volume: base,
            };
        }
        let remaining = deadline - now;
        let volume = (remaining <= FADE).then(|| {
            self.fading.set(true);
            let ratio = remaining.as_secs_f64() / FADE.as_secs_f64();
            base * ratio * ratio
        });
        SleepTick::Running {
            remaining_secs: remaining.as_secs(),
            volume,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expires_once_and_restores_volume() {
        let t = SleepTimer::default();
        let now = Instant::now();
        t.start(now, Duration::from_secs(60), 0.8);
        assert_eq!(
            t.tick(now + Duration::from_secs(10)),
            SleepTick::Running {
                remaining_secs: 50,
                volume: None
            }
        );
        assert!(matches!(
            t.tick(now + Duration::from_secs(50)),
            SleepTick::Running { volume: Some(v), .. } if v < 0.8
        ));
        assert_eq!(
            t.tick(now + Duration::from_secs(60)),
            SleepTick::Expired {
                restore_volume: 0.8
            }
        );
        assert_eq!(t.tick(now + Duration::from_secs(61)), SleepTick::Idle);
    }

    #[test]
    fn restarting_mid_fade_keeps_the_real_volume() {
        let t = SleepTimer::default();
        let now = Instant::now();
        t.start(now, Duration::from_secs(20), 1.0);
        t.tick(now + Duration::from_secs(15)); // fading, engine volume is now quiet
        assert_eq!(
            t.start(now + Duration::from_secs(15), Duration::from_secs(5), 0.06),
            Some(1.0)
        );
        assert_eq!(
            t.tick(now + Duration::from_secs(30)),
            SleepTick::Expired {
                restore_volume: 1.0
            }
        );
    }

    #[test]
    fn volume_changed_while_running_is_kept() {
        let t = SleepTimer::default();
        let now = Instant::now();
        t.start(now, Duration::from_secs(5), 1.0);
        t.user_changed_volume(0.3);
        assert_eq!(
            t.tick(now + Duration::from_secs(6)),
            SleepTick::Expired {
                restore_volume: 0.3
            }
        );
    }
}
