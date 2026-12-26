//! What the operating system shows outside the window.
//!
//! The jobs this program runs take minutes, and the window is not in front for
//! all of them — a user who starts a stick being made and switches to a browser
//! still has to find out how it ended. Two mechanisms cover that: a
//! notification the shell raises on its own, and a progress bar drawn on the
//! taskbar button so the state is visible without restoring the window.
//!
//! Both are *intentions*, like everything else in [`crate::session::Effect`].
//! Core decides that a job ended and what to say about it; turning that into
//! `Shell_NotifyIcon` and `ITaskbarList3` calls is the front end's job, for the
//! same reason opening windows and running processes is.

/// A notification raised by the shell, outside the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeNotice {
    /// The headline. Kept short — the shell truncates long ones without
    /// warning rather than wrapping them.
    pub title: String,
    /// The line beneath it.
    pub body: String,
    /// Whether to show it as a failure rather than a success.
    ///
    /// The shell picks the icon and the sound from this, so it is not merely
    /// decorative: a failed job that arrives looking like a finished one is
    /// worse than no notification at all.
    pub is_error: bool,
}

/// What the taskbar button shows while — and just after — a job runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TaskbarState {
    /// No job. The button goes back to carrying no bar at all.
    Clear,
    /// A job in flight, `0.0`–`1.0` of the way through.
    Running { percent: f32 },
    /// A job that finished well.
    Done,
    /// A job that failed. The bar goes red and stays until the next job, so the
    /// outcome is still legible after the notification has gone.
    Error,
}

impl TaskbarState {
    /// The percentage to draw, or `None` when there is nothing to draw.
    ///
    /// The front end works in whole numbers, so this is where the float is
    /// turned into one and clamped — a caller that passes `1.5` gets `1.0`
    /// rather than a bar that overfills.
    pub fn percent(self) -> Option<u8> {
        match self {
            TaskbarState::Running { percent } => {
                let clamped = percent.clamp(0.0, 1.0);
                // `as` would truncate 0.999 to 99, which reads as stuck.
                Some((clamped * 100.0).round() as u8)
            }
            TaskbarState::Done => Some(100),
            TaskbarState::Error => Some(100),
            TaskbarState::Clear => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percentage_is_clamped_and_rounded() {
        // Rounded, not truncated: 0.999 is "finished" to a reader, and a bar
        // that stops at 99 next to a completed job looks like a bug.
        assert_eq!(TaskbarState::Running { percent: 0.999 }.percent(), Some(100));
        assert_eq!(TaskbarState::Running { percent: 0.5 }.percent(), Some(50));
        assert_eq!(TaskbarState::Running { percent: 0.0 }.percent(), Some(0));

        // Out-of-range input is the caller's mistake, but a bar that overflows
        // is worse than one that saturates.
        assert_eq!(TaskbarState::Running { percent: 1.7 }.percent(), Some(100));
        assert_eq!(TaskbarState::Running { percent: -3.0 }.percent(), Some(0));
    }

    #[test]
    fn the_outcomes_draw_a_full_bar_and_an_idle_one_draws_nothing() {
        assert_eq!(TaskbarState::Done.percent(), Some(100));
        assert_eq!(TaskbarState::Error.percent(), Some(100));
        assert_eq!(TaskbarState::Clear.percent(), None);
    }
}
