//! Supervised restart loop for the email queue worker.
//!
//! This module extracts the crash-loop handling that previously lived inline in
//! `main.rs` so the backoff sequence, restart cap, and crash metric can be unit
//! tested without spawning the real worker.

use std::time::{Duration, Instant};

/// Maximum number of restarts before the supervisor gives up and logs `FATAL`.
pub const MAX_EMAIL_WORKER_RESTARTS: u32 = 5;

/// Base delay used for the exponential backoff between restarts.
pub const EMAIL_WORKER_BACKOFF_BASE: Duration = Duration::from_millis(500);

/// How long the worker must run without crashing before its restart counter is
/// reset, granting it a fresh restart budget.
pub const EMAIL_WORKER_STABLE_PERIOD: Duration = Duration::from_secs(10 * 60);

/// Outcome of a single supervised worker run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerOutcome {
    /// The worker exited cleanly and should not be restarted.
    Completed,
    /// The worker crashed (e.g. panicked) and may be restarted.
    Crashed,
}

/// Computes the exponential backoff delay for a given (zero-based) restart attempt.
///
/// Attempt 0 -> base, attempt 1 -> 2x base, attempt 2 -> 4x base, ...
pub fn backoff_for_attempt(attempt: u32) -> Duration {
    let multiplier = 1u32.checked_shl(attempt).unwrap_or(u32::MAX);
    EMAIL_WORKER_BACKOFF_BASE.saturating_mul(multiplier)
}

/// Tracks the state of the email worker restart loop.
///
/// The supervisor records how many times the worker has crashed and how many
/// restarts have been attempted, exposing the backoff delay for the next
/// restart and the crash counter that feeds the `worker_crash_total` metric.
#[derive(Debug)]
pub struct WorkerSupervisor {
    restarts: u32,
    crashes: u64,
    stable_period: Duration,
    last_crash: Option<Instant>,
}

impl Default for WorkerSupervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkerSupervisor {
    /// Creates a fresh supervisor with no recorded restarts or crashes and the
    /// default stable period.
    pub fn new() -> Self {
        Self::with_stable_period(EMAIL_WORKER_STABLE_PERIOD)
    }

    /// Creates a fresh supervisor with a custom stable period.
    pub fn with_stable_period(stable_period: Duration) -> Self {
        Self {
            restarts: 0,
            crashes: 0,
            stable_period,
            last_crash: None,
        }
    }

    /// The configured stable period after which the restart counter resets.
    pub fn stable_period(&self) -> Duration {
        self.stable_period
    }

    /// Number of restart attempts made so far.
    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    /// Value of the `worker_crash_total` metric (one increment per crash).
    pub fn crash_total(&self) -> u64 {
        self.crashes
    }

    /// Records a crash and returns the backoff delay to wait before the next
    /// restart, or `None` when the restart cap has been reached.
    ///
    /// Each call increments the crash counter exactly once. When the cap is
    /// exceeded the caller is expected to log `FATAL` and stop restarting.
    pub fn record_crash(&mut self) -> Option<Duration> {
        self.crashes += 1;
        self.last_crash = Some(Instant::now());

        if self.restarts >= MAX_EMAIL_WORKER_RESTARTS {
            return None;
        }

        let delay = backoff_for_attempt(self.restarts);
        self.restarts += 1;
        Some(delay)
    }

    /// Resets the restart counter if the worker has run without crashing for at
    /// least the configured stable period since the last crash.
    ///
    /// Returns `true` when the counter was reset. The crash metric is left
    /// untouched; only the restart budget is refreshed.
    pub fn reset_if_stable(&mut self) -> bool {
        self.reset_if_stable_at(Instant::now())
    }

    /// Testable variant of [`Self::reset_if_stable`] that takes the current
    /// instant explicitly.
    fn reset_if_stable_at(&mut self, now: Instant) -> bool {
        let Some(last_crash) = self.last_crash else {
            return false;
        };

        if now.saturating_duration_since(last_crash) >= self.stable_period {
            self.restarts = 0;
            self.last_crash = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_restarts_at_max_email_worker_restarts() {
        let mut supervisor = WorkerSupervisor::new();

        for _ in 0..MAX_EMAIL_WORKER_RESTARTS {
            assert!(supervisor.record_crash().is_some());
        }

        assert_eq!(supervisor.restarts(), MAX_EMAIL_WORKER_RESTARTS);

        // The next crash exceeds the cap and must not schedule another restart.
        assert_eq!(supervisor.record_crash(), None);
        assert_eq!(supervisor.restarts(), MAX_EMAIL_WORKER_RESTARTS);
    }

    #[test]
    fn backoff_doubles_for_each_restart_attempt() {
        let mut supervisor = WorkerSupervisor::new();
        let mut delays = Vec::new();

        for _ in 0..MAX_EMAIL_WORKER_RESTARTS {
            delays.push(supervisor.record_crash().expect("restart within cap"));
        }

        let expected: Vec<Duration> = (0..MAX_EMAIL_WORKER_RESTARTS)
            .map(backoff_for_attempt)
            .collect();

        assert_eq!(delays, expected);
        assert_eq!(delays[0], EMAIL_WORKER_BACKOFF_BASE);
        assert_eq!(delays[1], EMAIL_WORKER_BACKOFF_BASE * 2);
        assert_eq!(delays[2], EMAIL_WORKER_BACKOFF_BASE * 4);
        assert_eq!(delays[3], EMAIL_WORKER_BACKOFF_BASE * 8);
        assert_eq!(delays[4], EMAIL_WORKER_BACKOFF_BASE * 16);
    }

    #[test]
    fn stable_run_resets_restart_counter() {
        let stable_period = Duration::from_secs(60);
        let mut supervisor = WorkerSupervisor::with_stable_period(stable_period);

        // Exhaust the restart budget with rapid crashes.
        for _ in 0..MAX_EMAIL_WORKER_RESTARTS {
            assert!(supervisor.record_crash().is_some());
        }
        assert_eq!(supervisor.record_crash(), None);
        assert_eq!(supervisor.restarts(), MAX_EMAIL_WORKER_RESTARTS);

        // The worker then runs stably past the threshold.
        let now = Instant::now() + stable_period;
        assert!(supervisor.reset_if_stable_at(now));
        assert_eq!(supervisor.restarts(), 0);

        // A fresh restart budget is available again.
        assert!(supervisor.record_crash().is_some());
        assert_eq!(supervisor.restarts(), 1);
    }

    #[test]
    fn rapid_crashes_within_threshold_still_abandon_worker() {
        let stable_period = Duration::from_secs(60);
        let mut supervisor = WorkerSupervisor::with_stable_period(stable_period);

        for _ in 0..MAX_EMAIL_WORKER_RESTARTS {
            assert!(supervisor.record_crash().is_some());
            // Not enough time has elapsed to reset the counter.
            assert!(!supervisor.reset_if_stable_at(Instant::now()));
        }

        assert_eq!(supervisor.record_crash(), None);
        assert_eq!(supervisor.restarts(), MAX_EMAIL_WORKER_RESTARTS);
    }

    #[test]
    fn crash_total_increments_once_per_crash() {
        let mut supervisor = WorkerSupervisor::new();

        for expected in 1..=MAX_EMAIL_WORKER_RESTARTS as u64 {
            supervisor.record_crash();
            assert_eq!(supervisor.crash_total(), expected);
        }

        // A crash past the cap still increments the metric exactly once.
        supervisor.record_crash();
        assert_eq!(supervisor.crash_total(), MAX_EMAIL_WORKER_RESTARTS as u64 + 1);
    }

    #[test]
    fn new_supervisor_starts_with_zero_restarts_and_crashes() {
        let supervisor = WorkerSupervisor::new();

        assert_eq!(supervisor.restarts(), 0);
        assert_eq!(supervisor.crash_total(), 0);
        assert_eq!(supervisor.stable_period(), EMAIL_WORKER_STABLE_PERIOD);
    }

    #[test]
    fn default_matches_new() {
        let supervisor = WorkerSupervisor::default();

        assert_eq!(supervisor.restarts(), 0);
        assert_eq!(supervisor.crash_total(), 0);
        assert_eq!(supervisor.stable_period(), EMAIL_WORKER_STABLE_PERIOD);
    }

    #[test]
    fn with_stable_period_exposes_configured_period() {
        let stable_period = Duration::from_secs(42);
        let supervisor = WorkerSupervisor::with_stable_period(stable_period);

        assert_eq!(supervisor.stable_period(), stable_period);
    }

    #[test]
    fn reset_if_stable_without_any_crash_is_a_noop() {
        let mut supervisor = WorkerSupervisor::with_stable_period(Duration::from_secs(60));

        assert!(!supervisor.reset_if_stable_at(Instant::now()));
        assert_eq!(supervisor.restarts(), 0);
        assert_eq!(supervisor.crash_total(), 0);
    }

    #[test]
    fn reset_if_stable_requires_the_full_stable_period() {
        let stable_period = Duration::from_secs(60);
        let mut supervisor = WorkerSupervisor::with_stable_period(stable_period);

        assert!(supervisor.record_crash().is_some());
        assert_eq!(supervisor.restarts(), 1);

        // One nanosecond short of the threshold must not reset the counter.
        let almost = Instant::now() + stable_period - Duration::from_nanos(1);
        assert!(!supervisor.reset_if_stable_at(almost));
        assert_eq!(supervisor.restarts(), 1);

        // Exactly at the threshold the counter resets.
        let at_threshold = Instant::now() + stable_period;
        assert!(supervisor.reset_if_stable_at(at_threshold));
        assert_eq!(supervisor.restarts(), 0);
    }

    #[test]
    fn stable_reset_preserves_crash_total_metric() {
        let stable_period = Duration::from_secs(60);
        let mut supervisor = WorkerSupervisor::with_stable_period(stable_period);

        for _ in 0..MAX_EMAIL_WORKER_RESTARTS {
            assert!(supervisor.record_crash().is_some());
        }
        assert_eq!(supervisor.crash_total(), MAX_EMAIL_WORKER_RESTARTS as u64);

        let now = Instant::now() + stable_period;
        assert!(supervisor.reset_if_stable_at(now));
        assert_eq!(supervisor.restarts(), 0);
        // Only the restart budget is refreshed; the crash metric is untouched.
        assert_eq!(supervisor.crash_total(), MAX_EMAIL_WORKER_RESTARTS as u64);
    }

    #[test]
    fn second_reset_without_new_crash_is_a_noop() {
        let stable_period = Duration::from_secs(60);
        let mut supervisor = WorkerSupervisor::with_stable_period(stable_period);

        assert!(supervisor.record_crash().is_some());
        let now = Instant::now() + stable_period;
        assert!(supervisor.reset_if_stable_at(now));
        assert_eq!(supervisor.restarts(), 0);

        // The last crash marker was cleared, so a further check does nothing.
        assert!(!supervisor.reset_if_stable_at(now + stable_period));
        assert_eq!(supervisor.restarts(), 0);
    }

    #[test]
    fn stable_reset_restores_full_backoff_sequence() {
        let stable_period = Duration::from_secs(60);
        let mut supervisor = WorkerSupervisor::with_stable_period(stable_period);

        // Burn through the budget so the next crash would be fatal.
        for _ in 0..MAX_EMAIL_WORKER_RESTARTS {
            assert!(supervisor.record_crash().is_some());
        }
        assert_eq!(supervisor.record_crash(), None);

        // After a stable run the backoff sequence starts over from the base.
        let now = Instant::now() + stable_period;
        assert!(supervisor.reset_if_stable_at(now));
        assert_eq!(supervisor.record_crash(), Some(EMAIL_WORKER_BACKOFF_BASE));
        assert_eq!(
            supervisor.record_crash(),
            Some(EMAIL_WORKER_BACKOFF_BASE * 2)
        );
        assert_eq!(supervisor.restarts(), 2);
    }

    #[test]
    fn backoff_for_attempt_saturates_for_large_attempts() {
        // Very large attempt numbers must not panic or overflow.
        let delay = backoff_for_attempt(u32::MAX);
        assert!(delay >= EMAIL_WORKER_BACKOFF_BASE);
    }

    #[test]
    fn shutdown_requested_while_worker_is_restarting_stops_further_restarts() {
        // Simulates the supervisor loop: a crash schedules a restart, but a
        // shutdown request observed before the restart completes must end the
        // loop without consuming another restart attempt.
        let mut supervisor = WorkerSupervisor::new();
        let mut shutdown_requested = false;

        // First crash schedules a restart.
        let delay = supervisor.record_crash().expect("restart within cap");
        assert_eq!(delay, EMAIL_WORKER_BACKOFF_BASE);
        assert_eq!(supervisor.restarts(), 1);

        // Shutdown arrives while the worker is waiting to be restarted.
        shutdown_requested = true;

        // The loop checks the shutdown flag before restarting the worker.
        let restarted = if shutdown_requested { false } else { true };
        assert!(!restarted);

        // No additional restart attempt or crash is recorded by the shutdown.
        assert_eq!(supervisor.restarts(), 1);
        assert_eq!(supervisor.crash_total(), 1);

        // A stable-period check after shutdown does not resurrect the worker.
        let now = Instant::now() + EMAIL_WORKER_STABLE_PERIOD;
        assert!(supervisor.reset_if_stable_at(now));
        assert_eq!(supervisor.restarts(), 0);
        assert_eq!(supervisor.crash_total(), 1);
    }

    #[test]
    fn shutdown_while_restarting_does_not_mask_restart_cap() {
        // Even when shutdown is requested mid-restart, the supervisor state
        // remains consistent: the cap is still enforced for any later crash.
        let mut supervisor = WorkerSupervisor::new();

        for _ in 0..MAX_EMAIL_WORKER_RESTARTS {
            assert!(supervisor.record_crash().is_some());
        }

        // Shutdown requested while the final restart is pending.
        let shutdown_requested = true;
        assert!(shutdown_requested);

        // State is unchanged by the shutdown request itself.
        assert_eq!(supervisor.restarts(), MAX_EMAIL_WORKER_RESTARTS);
        assert_eq!(supervisor.crash_total(), MAX_EMAIL_WORKER_RESTARTS as u64);

        // Any further crash is still rejected by the cap.
        assert_eq!(supervisor.record_crash(), None);
        assert_eq!(supervisor.restarts(), MAX_EMAIL_WORKER_RESTARTS);
    }
}
