//! A simulation whose cloth has come to rest pauses itself, and stops redrawing, until
//! something changes: an edit, a grab, a pose, the simulation settings. The play button stays
//! on, so the cloth carries on by itself at the next change.
use fashioncraft::agent_check::{SETTLED_MAX_SPEED, SETTLED_RMS_SPEED};
use fashioncraft::vbd::VbdSettings;
use glam::DVec3;

/// How long the cloth must stay still before the simulation pauses, simulated seconds. A
/// drape starts still before it falls, and a seam can hold the cloth for a moment.
pub(super) const REST_HOLD_S: f64 = 0.5;

/// What the simulation is run on: when any of it changes, a resting simulation carries on.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RestKey {
    pub generation: u64,
    /// The compiled garment and the body, by identity: a new one is a change.
    pub garment: usize,
    pub collider: usize,
    pub settings: VbdSettings,
    pub grabbing: bool,
}

#[derive(Default)]
pub(super) struct RestWatch {
    /// Simulated time from which the cloth has been still, in this run.
    still_since: Option<f64>,
    /// What the simulation was when it paused.
    asleep: Option<RestKey>,
}

/// Whether cloth moving at `v` is still: slow on average and nowhere fast.
pub(super) fn still(v: &[DVec3]) -> bool {
    if v.is_empty() {
        return false;
    }
    let (sum, max) = v.iter().fold((0., 0f64), |(sum, max), v| {
        let s2 = v.length_squared();
        (sum + s2, max.max(s2))
    });
    (sum / v.len() as f64).sqrt() < SETTLED_RMS_SPEED && max.sqrt() < SETTLED_MAX_SPEED
}

impl RestWatch {
    /// Notes a step that reached simulated time `time` with velocities `v`; true once the
    /// cloth has stayed still for [`REST_HOLD_S`].
    pub(super) fn observe(&mut self, time: f64, v: &[DVec3]) -> bool {
        if !still(v) {
            self.still_since = None;
            return false;
        }
        // A step back in time (a reset, a reload) starts the count again.
        let since = match self.still_since {
            Some(since) if since <= time => since,
            _ => {
                self.still_since = Some(time);
                time
            }
        };
        time - since >= REST_HOLD_S
    }
    pub(super) fn asleep(&self) -> bool {
        self.asleep.is_some()
    }
    pub(super) fn sleep(&mut self, key: RestKey) {
        self.asleep = Some(key);
    }
    /// Wakes a resting simulation whose `key` changed; whether it woke.
    pub(super) fn wake_if_changed(&mut self, key: &RestKey) -> bool {
        if self.asleep.as_ref().is_some_and(|k| k != key) {
            self.reset();
            return true;
        }
        false
    }
    /// Forgets the rest: the next run counts afresh.
    pub(super) fn reset(&mut self) {
        self.asleep = None;
        self.still_since = None;
    }
}

/// What the simulation is doing, as the toolbar's button and the status bar's dot show it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SimUiState {
    /// No pieces: nothing to simulate.
    Empty,
    /// Paused, and the pattern, a seam or a fabric changed since the cloth last moved.
    Stale,
    /// Running; `progress` estimates how close the cloth is to rest, 0 to 1 (a UI estimate
    /// from the settling speed, not a convergence proof).
    Simulating { progress: f32 },
    /// Running but asleep: the cloth came to rest and waits for the next change.
    Settled,
    /// Paused by hand, nothing changed since.
    Paused,
}

impl SimUiState {
    pub(super) fn derive(
        pieces: usize,
        playing: bool,
        resting: bool,
        stale: bool,
        progress: f32,
    ) -> Self {
        if pieces == 0 {
            Self::Empty
        } else if playing && resting {
            Self::Settled
        } else if playing {
            Self::Simulating {
                progress: if progress.is_finite() {
                    progress.clamp(0., 1.)
                } else {
                    0.
                },
            }
        } else if stale {
            Self::Stale
        } else {
            Self::Paused
        }
    }
}

/// How close cloth moving at `v` is to the settling speed, 0 (fast) to 1 (still), for a
/// progress hint. Root-mean-square speed against [`SETTLED_RMS_SPEED`], on a log scale.
pub(super) fn settling_progress(v: &[DVec3]) -> f32 {
    if v.is_empty() {
        return 0.;
    }
    let rms = (v.iter().map(|v| v.length_squared()).sum::<f64>() / v.len() as f64).sqrt();
    if rms <= SETTLED_RMS_SPEED {
        return 1.;
    }
    // Ten times the settling speed or more reads as 0 %.
    (1. - (rms / SETTLED_RMS_SPEED).log10()).clamp(0., 1.) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(generation: u64) -> RestKey {
        RestKey {
            generation,
            garment: 1,
            collider: 2,
            settings: VbdSettings::default(),
            grabbing: false,
        }
    }

    #[test]
    fn still_cloth_rests_after_the_hold_and_moving_cloth_never() {
        let mut watch = RestWatch::default();
        let slow = vec![DVec3::new(0.001, 0., 0.); 10];
        let fast = vec![DVec3::new(0.2, 0., 0.); 10];
        let dt = 1. / 60.;
        let mut t = 0.;
        // Moving cloth never rests.
        for _ in 0..120 {
            t += dt;
            assert!(!watch.observe(t, &fast));
        }
        // Still cloth rests once it has been still for the hold, not before.
        let start = t + dt;
        let mut rested = None;
        for _ in 0..120 {
            t += dt;
            if watch.observe(t, &slow) {
                rested.get_or_insert(t);
            }
        }
        let rested = rested.expect("still cloth rests");
        assert!(rested - start >= REST_HOLD_S - 1e-9 && rested - start < REST_HOLD_S + 2. * dt);
        // One fast vertex is enough to keep it going.
        let mut one = slow.clone();
        one[3] = DVec3::new(0., -0.1, 0.);
        assert!(!still(&one));
        assert!(!still(&[]));
    }

    #[test]
    fn a_change_wakes_a_resting_simulation_and_the_same_key_does_not() {
        let mut watch = RestWatch::default();
        watch.sleep(key(4));
        assert!(watch.asleep());
        assert!(!watch.wake_if_changed(&key(4)));
        assert!(watch.asleep());
        let mut grabbed = key(4);
        grabbed.grabbing = true;
        assert!(watch.wake_if_changed(&grabbed));
        assert!(!watch.asleep());
        watch.sleep(key(4));
        let mut windy = key(4);
        windy.settings.friction = 0.5;
        assert!(watch.wake_if_changed(&windy));
        watch.sleep(key(4));
        assert!(watch.wake_if_changed(&key(5)));
    }

    #[test]
    fn a_step_back_in_time_starts_the_count_again() {
        let mut watch = RestWatch::default();
        let slow = vec![DVec3::ZERO; 4];
        assert!(!watch.observe(1.0, &slow));
        assert!(!watch.observe(1.3, &slow));
        // Reset to the start: the earlier stillness no longer counts.
        assert!(!watch.observe(0.1, &slow));
        assert!(!watch.observe(0.4, &slow));
        assert!(watch.observe(0.6, &slow));
    }

    #[test]
    fn resting_sets_settled_state_not_simulating() {
        use super::SimUiState as S;
        assert_eq!(S::derive(0, true, true, true, 1.), S::Empty);
        assert_eq!(S::derive(3, true, true, false, 1.), S::Settled);
        assert_eq!(
            S::derive(3, true, false, false, 0.4),
            S::Simulating { progress: 0.4 }
        );
        assert_eq!(
            S::derive(3, true, false, false, f32::NAN),
            S::Simulating { progress: 0. }
        );
        assert_eq!(S::derive(3, false, false, true, 0.), S::Stale);
        assert_eq!(S::derive(3, false, false, false, 0.), S::Paused);
        let still = vec![DVec3::ZERO; 4];
        assert_eq!(super::settling_progress(&still), 1.);
        let fast = vec![DVec3::new(100. * SETTLED_RMS_SPEED, 0., 0.); 4];
        assert_eq!(super::settling_progress(&fast), 0.);
        assert_eq!(super::settling_progress(&[]), 0.);
    }
}
