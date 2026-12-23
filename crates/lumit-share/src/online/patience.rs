use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(120);
const SLOWEST: u64 = 16 << 10;

/// How long to wait for the answer to a batch of `bytes` that goes round the
/// socket: one large edit can't be cut down, so a slow line needs longer for it.
pub(super) fn patience(bytes: usize) -> Duration {
    PATIENCE + Duration::from_secs(bytes as u64 / SLOWEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_edit_has_time_to_cross_a_slow_line() {
        let megabit = 125_000;
        for bytes in [600_000, 20_000_000, 60_000_000] {
            assert!(patience(bytes) > Duration::from_secs(bytes as u64 / megabit) * 2);
        }
    }
}
