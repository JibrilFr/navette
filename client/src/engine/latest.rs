//! Which copy is the latest one.

use navette_core::id::DeviceId;

/// Nobody knows how long a packet travelled: two times that are closer than this may be in the wrong order.
const UNCERTAIN: u128 = 10_000;

/// When something was copied.
#[derive(Clone, Copy, Debug)]
pub(super) struct CopiedAt {
    /// On the steady clock of this device. It is an estimate if it comes from another one.
    steady: i128,
    /// The device where it was copied, and the time there.
    made: Option<(DeviceId, u64)>,
}

impl CopiedAt {
    /// Before everything else.
    pub(super) const NEVER: Self = Self { steady: i128::MIN, made: None };

    /// On this device.
    pub(super) fn here(steady: u64) -> Self {
        Self { steady: i128::from(steady), made: None }
    }

    /// On another device, at this time of its clock.
    pub(super) fn there(steady: i128, device: DeviceId, time: u64) -> Self {
        Self { steady, made: Some((device, time)) }
    }

    /// Whether what was just received is later than what was received or copied before. If nothing tells, it is.
    pub(super) fn replaces(&self, before: &Self) -> bool {
        match (self.made, before.made) {
            // The device where both were copied knows their order.
            (Some((device, time)), Some((same, earlier)))
                if device == same && self.steady.abs_diff(before.steady) < UNCERTAIN =>
            {
                time >= earlier
            }
            _ => self.steady >= before.steady,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_of_two_close_copies_knows_their_order() {
        let [phone, laptop] = [1, 2].map(|number| DeviceId([number; 16]));
        let before = CopiedAt::there(1_000, phone, 50);
        // It travelled faster.
        assert!(CopiedAt::there(990, phone, 60).replaces(&before));
        assert!(CopiedAt::there(990, phone, 50).replaces(&before));
        assert!(!CopiedAt::there(1_010, phone, 40).replaces(&before));
        // The clock of the phone was changed meanwhile.
        assert!(CopiedAt::there(20_000, phone, 40).replaces(&before));
        assert!(!CopiedAt::there(-20_000, phone, 60).replaces(&before));
        // Their clocks cannot be compared.
        assert!(!CopiedAt::there(990, laptop, 60).replaces(&before));
        assert!(CopiedAt::there(1_000, laptop, 40).replaces(&before));
        assert!(!CopiedAt::there(1_000, phone, 60).replaces(&CopiedAt::here(1_001)));
        assert!(before.replaces(&CopiedAt::NEVER));
    }
}
