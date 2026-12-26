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

/// Critically damped spring for position glides (island avoidance / return).
///
/// Unlike pure exponential decay it starts gently, reaches peak velocity
/// smoothly and settles with zero overshoot, and unlike a fixed-duration tween
/// a target reversal mid-glide keeps its velocity continuous instead of jumping.
pub struct Spring {
    pub current: f32,
    pub target: f32,
    pub velocity: f32,
    omega: f32,
    settled: f32,
}

impl Spring {
    pub const fn new(at: f32, omega: f32, settled: f32) -> Self {
        Self {
            current: at,
            target: at,
            velocity: 0.0,
            omega,
            settled,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.current = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn running(&self) -> bool {
        (self.target - self.current).abs() > self.settled
            || self.velocity.abs() > self.settled * 20.0
    }

    /// Exact critically damped step (`x(t) = (x0 + (v0 + w*x0)*t) * e^(-w*t)`),
    /// unconditionally stable even if a frame stalls and `dt` is clamped.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.running() {
            self.current = self.target;
            self.velocity = 0.0;
            return false;
        }
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 || self.omega <= 0.0 {
            self.current = self.target;
            self.velocity = 0.0;
            return false;
        }
        let w = self.omega;
        let x = self.current - self.target;
        let e = (-w * dt).exp();
        let c = self.velocity + w * x;
        let nx = (x + c * dt) * e;
        let nv = (self.velocity - w * c * dt) * e;
        self.current = self.target + nx;
        self.velocity = nv;
        if (self.target - self.current).abs() <= self.settled
            && self.velocity.abs() <= self.settled * 20.0
        {
            self.current = self.target;
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::Spring;

    #[test]
    fn spring_glides_to_target_without_overshoot() {
        let mut s = Spring::new(0.0, 20.0, 0.003);
        s.set_target(1.0);
        let mut prev = 0.0;
        let mut steps = 0;
        while s.step(1.0 / 120.0) {
            assert!(s.current >= prev - 1e-6, "monotonic forward glide");
            assert!(s.current <= 1.0 + 1e-6, "no overshoot above target");
            prev = s.current;
            steps += 1;
            assert!(steps < 600, "must settle within 5s");
        }
        assert_eq!(s.current, 1.0);
        assert!(steps as f32 / 120.0 >= 0.15, "not an instant snap");
        assert!(steps as f32 / 120.0 <= 0.5, "settles briskly");
    }

    #[test]
    fn spring_reverses_mid_flight_without_jump() {
        let mut s = Spring::new(0.0, 20.0, 0.003);
        s.set_target(1.0);
        for _ in 0..8 {
            s.step(1.0 / 60.0);
        }
        let before = s.current;
        assert!(before > 0.05 && before < 1.0);
        s.set_target(0.0);
        let mut prev = before;
        for _ in 0..120 {
            if !s.step(1.0 / 120.0) {
                break;
            }
            assert!((s.current - prev).abs() < 0.08, "continuous step on reversal");
            prev = s.current;
        }
        assert!((s.current - 0.0).abs() < 0.01, "returns to origin");
    }
}
