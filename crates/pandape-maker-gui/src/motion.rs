//! Wall-clock exponential easing for shell animations (rail width, page fade,
//! notice fold and dialog scrim).
//!
//! CPUI's built-in `Transition` scales its duration by the size of the change
//! and advances on CPUI's pass clock, which stretched short animations out on
//! software-rendered frames. The old Iced shell used a simple exponential ease
//! (`tau = 0.055s`, closing ~95% of the gap in `3 * tau`). We keep that exact
//! curve but tighten `tau` slightly to 0.042s (~126ms to 95%) so shell motion
//! feels brisk without snapping.

pub const EASE_TAU: f32 = 0.042;

#[derive(Debug, Clone, Copy)]
pub struct Ease {
    pub current: f32,
    pub target: f32,
    tau: f32,
    settled: f32,
}

impl Ease {
    pub const fn new(at: f32, tau: f32, settled: f32) -> Self {
        Self {
            current: at,
            target: at,
            tau,
            settled,
        }
    }

    pub fn fade() -> Self {
        Self::new(1.0, EASE_TAU, 0.004)
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.current = value;
        self.target = value;
    }

    pub fn running(&self) -> bool {
        (self.target - self.current).abs() > self.settled
    }

    /// Advances by `dt` seconds (clamped to 50 ms like the old shell so a slow
    /// frame never turns into a teleport). Returns true while still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.running() {
            self.current = self.target;
            return false;
        }
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 || self.tau <= 0.0 {
            self.current = self.target;
            return false;
        }
        let fraction = 1.0 - (-dt / self.tau).exp();
        self.current += (self.target - self.current) * fraction;
        if (self.target - self.current).abs() <= self.settled {
            self.current = self.target;
            return false;
        }
        true
    }
}
