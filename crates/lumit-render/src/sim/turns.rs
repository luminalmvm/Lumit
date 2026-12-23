use std::collections::VecDeque;

use web_time::Instant;

use super::room::UNUSED;

const REMEMBERED: usize = 64;

#[derive(Default)]
pub(super) struct Turns {
    used: VecDeque<([u8; 32], Instant)>,
    last: Option<Instant>,
}

impl Turns {
    pub(super) fn used(&mut self, name: [u8; 32], now: Instant) {
        let at = self.used.iter().position(|(n, _)| *n == name);
        let last = at.and_then(|at| self.used.remove(at)).map(|(_, t)| t);
        self.last = last.filter(|t| now.saturating_duration_since(*t) < UNUSED);
        self.used.push_front((name, now));
        self.used.truncate(REMEMBERED);
    }

    pub(super) fn surplus(&self, live: &[(u64, Instant)], most: u64) -> Option<usize> {
        let held: u64 = live.iter().map(|(bytes, _)| *bytes).sum();
        let oldest = live.len().checked_sub(1)?;
        if oldest == 0 || held <= most {
            return None;
        }
        let back = live.get(oldest).map(|(_, back)| *back);
        let idle = self.last.is_none_or(|last| back.is_some_and(|b| b < last));
        Some(if idle { oldest } else { 1 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use web_time::Duration;

    #[derive(Default)]
    struct Walks {
        turns: Turns,
        live: Vec<([u8; 32], Instant)>,
    }

    impl Walks {
        fn draw(&mut self, id: u8, now: Instant) -> bool {
            let name = [id; 32];
            let at = self.live.iter().position(|(n, _)| *n == name);
            if let Some(at) = at {
                self.live.remove(at);
            }
            self.turns.used(name, now);
            self.live.insert(0, (name, now));
            loop {
                let live: Vec<_> = self.live.iter().map(|(_, back)| (1, *back)).collect();
                match self.turns.surplus(&live, 3) {
                    Some(out) => self.live.remove(out),
                    None => return at.is_some(),
                };
            }
        }
    }

    #[test]
    fn walks_that_do_not_all_fit_take_turns_to_start_again() {
        let mut walks = Walks::default();
        let mut now = Instant::now();
        let mut frame = |ids: [u8; 4]| {
            let found = ids.iter().filter(|id| {
                now += Duration::from_millis(1);
                walks.draw(**id, now)
            });
            found.count()
        };
        assert_eq!(frame([1, 2, 3, 4]), 0);
        for _ in 0..20 {
            assert!(frame([1, 2, 3, 4]) >= 2);
        }
        let found: usize = (0..12).map(|_| frame([1, 2, 3, 4])).sum();
        assert!(found >= 32, "{found} of 48 went on from the last frame");
        for edit in 5..15 {
            assert!(frame([edit, 2, 3, 4]) >= 1, "an edit leaves the others");
        }
        assert!((0..12).map(|_| frame([14, 2, 3, 4])).sum::<usize>() >= 32);
    }
}
