//! Springs that move everything on the dock.

/// Longest time one step may cover. After a stall the motion goes on from where it was
/// instead of jumping.
const LONGEST: f32 = 0.034;
/// Longest inner step, short enough for the stiffest spring here.
const INNER: f32 = 0.004;

/// A value pulled towards `target`. Changing the target keeps the speed, so a movement can
/// turn around at any moment without a jolt.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub target: f32,
    /// Stiffness.
    pub k: f32,
    /// Damping.
    pub c: f32,
}

impl Spring {
    pub fn new(x: f32, k: f32, c: f32) -> Self {
        Self { x, v: 0.0, target: x, k, c }
    }

    /// Puts the value at `x`, at rest.
    pub fn snap(&mut self, x: f32) {
        (self.x, self.v, self.target) = (x, 0.0, x);
    }

    /// Moves on by `dt` seconds. Returns whether it is still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        self.step_held(dt, 1.0)
    }

    /// The same, `fast` times as fast. In several steps, or a long one would be cut short.
    pub fn step_fast(&mut self, dt: f32, fast: f32) -> bool {
        let steps = fast.ceil().max(1.0);
        (0..steps as u32).fold(false, |_, _| self.step(dt * fast / steps))
    }

    /// The same with its damping multiplied by `hold`: less lets it swing longer.
    pub fn step_held(&mut self, dt: f32, hold: f32) -> bool {
        let dt = dt.clamp(0.0, LONGEST);
        let steps = (dt / INNER).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as u32 {
            self.v += (-self.k * (self.x - self.target) - self.c * hold * self.v) * h;
            self.x += self.v * h;
        }
        let moving = (self.x - self.target).abs() >= 0.02 || self.v.abs() >= 0.05;
        if !moving {
            self.snap(self.target);
        }
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Spring, hz: f32, secs: f32) {
        for _ in 0..(hz * secs) as u32 {
            s.step(1.0 / hz);
        }
    }

    #[test]
    fn settles_exactly_on_target() {
        let mut s = Spring::new(0.0, 420.0, 24.0);
        s.target = 100.0;
        run(&mut s, 144.0, 2.0);
        assert_eq!((s.x, s.v), (100.0, 0.0));
        assert!(!s.step(1.0 / 144.0));
    }

    #[test]
    fn retarget_keeps_position_and_velocity() {
        let mut s = Spring::new(0.0, 420.0, 24.0);
        s.target = 100.0;
        run(&mut s, 144.0, 0.05);
        let (x, v) = (s.x, s.v);
        s.target = -50.0;
        assert_eq!((s.x, s.v), (x, v));
        assert!(v > 0.0);
    }

    #[test]
    fn same_path_at_60_and_144_hz() {
        let mut a = Spring::new(0.0, 190.0, 25.0);
        let mut b = Spring::new(0.0, 190.0, 25.0);
        a.target = 100.0;
        b.target = 100.0;
        run(&mut a, 60.0, 0.25);
        run(&mut b, 144.0, 0.25);
        assert!((a.x - b.x).abs() < 1.5);
    }

    #[test]
    fn held_less_it_swings_farther_and_still_comes_to_rest() {
        let farthest = |hold: f32| {
            let mut s = Spring::new(0.0, 420.0, 24.0);
            s.target = 100.0;
            let most = (0..432).fold(0.0f32, |most, _| {
                s.step_held(1.0 / 144.0, hold);
                most.max(s.x)
            });
            assert_eq!((s.x, s.v), (100.0, 0.0), "{hold}");
            most
        };
        assert!(farthest(0.5) > farthest(1.0) + 5.0 && farthest(1.8) < 101.0);
    }

    #[test]
    fn three_times_as_fast_it_is_there_in_a_third_of_the_time() {
        // Also where one frame is long: at 60 Hz, with all of the dock at twice its speed.
        let (mut usual, mut fast) = (Spring::new(0.0, 190.0, 22.0), Spring::new(0.0, 190.0, 22.0));
        (usual.target, fast.target) = (100.0, 100.0);
        for _ in 0..4 {
            (0..3).for_each(|_| _ = usual.step(2.0 / 60.0));
            fast.step_fast(2.0 / 60.0, 3.0);
            assert!((usual.x - fast.x).abs() < 0.01, "{} {}", usual.x, fast.x);
        }
    }

    #[test]
    fn long_stall_does_not_explode() {
        let mut s = Spring::new(0.0, 520.0, 40.0);
        s.target = 100.0;
        s.step(3.0);
        assert!(s.x.is_finite() && s.x.abs() < 200.0);
    }
}
