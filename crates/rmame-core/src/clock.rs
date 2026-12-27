/// Exact integer Bresenham fractional clock scheduler.
///
/// Converts `master_ticks` at rate `source_hz` into target ticks at `target_hz`
/// without floating-point drift over long play sessions.
#[derive(Debug, Clone, Copy)]
pub struct ClockDivider {
    source_hz: u64,
    target_hz: u64,
    accum: u64,
}

impl ClockDivider {
    pub const fn new(source_hz: u64, target_hz: u64) -> Self {
        Self {
            source_hz,
            target_hz,
            accum: 0,
        }
    }

    pub fn reset(&mut self) {
        self.accum = 0;
    }

    /// Fractional target tick, in units of 1/source_hz, for save states.
    pub fn remainder(&self) -> u64 {
        self.accum
    }

    pub fn set_remainder(&mut self, remainder: u64) -> Result<(), crate::CoreError> {
        if remainder >= self.source_hz {
            return Err(crate::CoreError::InvalidState(
                "clock remainder out of range".into(),
            ));
        }
        self.accum = remainder;
        Ok(())
    }

    /// Advance by `source_ticks` and return how many `target_hz` ticks elapsed.
    #[inline]
    pub fn step(&mut self, source_ticks: u64) -> u64 {
        self.accum += source_ticks * self.target_hz;
        let ticks = self.accum / self.source_hz;
        self.accum %= self.source_hz;
        ticks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_phase_matches_uninterrupted_clock() {
        let mut div = ClockDivider::new(3, 1);
        div.step(2);
        let mut restored = ClockDivider::new(3, 1);
        restored.set_remainder(div.remainder()).unwrap();
        assert!(restored.set_remainder(3).is_err());
        assert_eq!(restored.step(1), div.step(1));
        assert_eq!(restored.remainder(), 0);
    }

    #[test]
    fn exact_ratio_has_zero_drift() {
        // 12 MHz M68k -> 48 kHz audio over 1 full second
        let mut div = ClockDivider::new(12_000_000, 48_000);
        let mut total = 0;
        for _ in 0..60 {
            total += div.step(200_000);
        }
        assert_eq!(total, 48_000);
    }
}
