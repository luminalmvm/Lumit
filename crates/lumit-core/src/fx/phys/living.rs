use std::collections::VecDeque;

use super::emit_plan::{Splits, Walk};
use super::settings::Settings;
use super::twin::{mix32, unit_float};

const FURTHEST_DRAW: f64 = 5.68;
pub(super) const MOST_LIVES: f64 = 3.0;
const DRAWS_READ: u64 = 16_384;
const MARGIN: f64 = 1.01;
const HALF_BIT: f64 = 1.0 / 16_777_216.0;
const CLOCK_SLACK: f64 = 2e-7;
const STILL: f64 = 1e-6;
const ASKED: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Wave {
    from: Walk,
    by: f64,
    count: u64,
    draw: f64,
    mixed: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Living {
    at: Option<Walk>,
    waves: VecDeque<Wave>,
    count: u64,
    splits: Splits,
    aged: f64,
    asked: VecDeque<Walk>,
    counted: Option<(u64, u64)>,
}

fn furthest(first: u64, count: u64) -> f64 {
    if count > DRAWS_READ {
        return FURTHEST_DRAW;
    }
    let least = (0..count as u32)
        .map(|k| {
            let id = (first as u32).wrapping_add(k);
            mix32(mix32(id ^ 1_757_159_915) ^ 1_327_217_884)
        })
        .min();
    least.map_or(0.0, |x| {
        let u = f64::from(unit_float(x)).max(1e-7);
        (-2.0 * u.ln()).max(0.0).sqrt()
    })
}

fn longest(s: &Settings, mixed: bool, draw: f64) -> Option<f64> {
    let life = [s.event_life, s.event2_life, s.grain_trail_life]
        .into_iter()
        .filter(|_| mixed)
        .fold(s.life, f32::max);
    let spread = f64::from(s.life_jitter.abs());
    let times = if s.glow_kind == 0 {
        1.0
    } else {
        (draw * spread - 0.5 * spread * spread)
            .exp()
            .clamp(1.0, MOST_LIVES)
    };
    let life = f64::from(life) * times * MARGIN;
    (s.life.is_finite() && life.is_finite()).then_some(life.max(0.0))
}

impl Living {
    #[must_use]
    pub fn of(walk: &Walk) -> Self {
        let count = u64::from(walk.bound);
        let wave = Wave {
            from: *walk,
            by: 0.0,
            count,
            draw: FURTHEST_DRAW,
            mixed: true,
        };
        Self {
            at: Some(*walk),
            waves: (count > 0).then_some(wave).into_iter().collect(),
            count,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn known(walk: &Walk) -> Self {
        Self {
            counted: Some((u64::from(walk.bound), walk.births.serial)),
            ..Self::of(walk)
        }
    }

    fn since(&self, serial: u64) -> u64 {
        self.counted.map_or(u64::MAX, |(alive, at)| {
            alive.saturating_add(serial.wrapping_sub(at))
        })
    }

    #[must_use]
    pub fn slots(&self, was: &Walk, born: u64, splits: Splits) -> u64 {
        let bound = u64::from(was.bound);
        let (most, splits) = if self.at == Some(*was) {
            let most = self.count.min(self.since(was.births.serial));
            (most.min(bound), self.splits.most(splits))
        } else {
            (bound, splits)
        };
        most.saturating_add(born).saturating_mul(splits.family())
    }

    pub fn step(
        &mut self,
        was: &Walk,
        mut next: Walk,
        s: &Settings,
        splits: Option<Splits>,
    ) -> Walk {
        let Some(splits) = splits else {
            *self = Self::of(&next);
            return next;
        };
        if self.at != Some(*was) {
            *self = Self::of(was);
        }
        self.splits = self.splits.most(splits);
        let born = next.births.serial.wrapping_sub(was.births.serial);
        let dt = next.clock.time - was.clock.time;
        if dt > STILL {
            if let Some(life) = longest(s, true, FURTHEST_DRAW) {
                let rounds = dt * f64::from(s.step_rate.clamp(60.0, 50_000.0)) + 2.0;
                self.aged += (dt - rounds * life * HALF_BIT - CLOCK_SLACK).max(0.0);
            }
            let aged = self.aged;
            let mut gone = 0u64;
            let alone = self.splits.family() == 1;
            self.waves.retain(|wave| {
                let draw = if alone { wave.draw } else { FURTHEST_DRAW };
                let over = longest(s, wave.mixed, draw).is_some_and(|l| aged - wave.by > l);
                gone = gone.saturating_add(if over { wave.count } else { 0 });
                !over
            });
            self.count = self.count.saturating_sub(gone);
        }
        if born > 0 {
            self.waves.push_back(Wave {
                from: *was,
                by: self.aged,
                count: born,
                draw: furthest(was.births.serial, born),
                mixed: false,
            });
            self.count = self.count.saturating_add(born);
        }
        let most = self
            .count
            .min(self.since(next.births.serial))
            .saturating_mul(self.splits.family())
            .min(u64::from(next.bound));
        next.bound = u32::try_from(most).unwrap_or(next.bound);
        self.at = Some(next);
        next
    }

    #[must_use]
    pub fn oldest(&self) -> Option<Walk> {
        self.waves.front().map(|wave| wave.from)
    }

    pub fn ask(&mut self, walk: &Walk) {
        if self.at == Some(*walk) {
            self.asked.push_back(*walk);
            if self.asked.len() > ASKED {
                self.asked.pop_front();
            }
        }
    }

    pub fn answer(&mut self, walk: &Walk, alive: u32) {
        if let Some(at) = self.asked.iter().position(|w| w == walk) {
            self.asked.drain(..=at);
            self.counted = Some((u64::from(alive), walk.births.serial));
        }
    }

    #[must_use]
    pub fn counted(&self, walk: &Walk) -> bool {
        self.counted.is_some() && self.at == Some(*walk) && self.splits.family() == 1
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::fx::phys::emit_plan;
    use crate::time::FrameRate;

    #[test]
    fn no_wave_is_let_go_while_a_particle_of_it_could_live() {
        let at = |frame: i64| Settings {
            birth_rate: 700.0,
            glow_kind: 2,
            life: if frame < 30 { 0.4 } else { 0.25 },
            life_jitter: if frame < 60 { 0.0 } else { 0.2 },
            sim_speed: [1.0, 0.3, 0.0, 1.7][frame.rem_euclid(40) as usize / 10],
            step_rate: 1200.0,
            split_chance: 0.0,
            warm_up: 0.0,
            ..Settings::default()
        };
        let timing = emit_plan::timing(FrameRate::new(24, 1).unwrap(), &at(0));
        let mut walk = Walk::start(&timing);
        let mut living = Living::of(&walk);
        let mut known = Living::known(&walk);
        let mut births: Vec<(f64, u64)> = Vec::new();
        let mut tight = 0;
        for frame in 0..200 {
            let s = at(frame);
            let (next, span, _) = walk.born(&timing, &s, &[], 1_000_000);
            births.push((span.end, next.births.serial - walk.births.serial));
            let times = if s.life_jitter > 0.0 { 3.0 } else { 1.0 };
            let life = f64::from(s.life) * times;
            if span.end > span.begin {
                births.retain(|(end, _)| span.end - end <= life);
            }
            let same = known.step(&walk, next, &s, Some(Splits::default()));
            walk = living.step(&walk, next, &s, Some(Splits::default()));
            assert_eq!(same, walk);
            assert!(known.counted(&walk) && !living.counted(&walk));
            let alive: u64 = births.iter().map(|(_, n)| n).sum();
            if s.life_jitter == 0.0 {
                assert!(u64::from(walk.bound) >= alive, "frame {frame}");
                tight += i32::from(u64::from(walk.bound) <= alive + 700 / 24 * 2 + 2);
            }
        }
        assert!(tight > 40, "{tight}");
        assert!(walk.births.serial > 2 * u64::from(walk.bound));
        living.ask(&walk);
        living.answer(&walk, 3);
        let (next, ..) = walk.born(&timing, &at(200), &[], 1_000_000);
        let born = next.births.serial - walk.births.serial;
        let walk = living.step(&walk, next, &at(200), Some(Splits::default()));
        assert_eq!(u64::from(walk.bound), 3 + born);
    }

    #[test]
    fn a_family_is_kept_for_as_long_as_any_child_could_live() {
        let s = Settings {
            birth_rate: 24.0,
            glow_kind: 2,
            life: 0.5,
            life_jitter: 0.2,
            warm_up: 0.0,
            burn_secs: 1.0,
            split_chance: 0.5,
            split_generations: 1,
            grain_trail_rate: 0.0,
            event_on: 0,
            event2_on: 0,
            ..Settings::default()
        };
        let timing = emit_plan::timing(FrameRate::new(24, 1).unwrap(), &s);
        let splitting = Splits::of(&s, false).unwrap();
        assert!(splitting.family() > 1);
        let oldest = |splits: Splits| {
            let mut walk = Walk::start(&timing);
            let mut living = Living::of(&walk);
            for _ in 0..200 {
                let (next, ..) = walk.born(&timing, &s, &[], 1_000_000);
                walk = living.step(&walk, next, &s, Some(splits));
            }
            let from = living.oldest().unwrap();
            walk.clock.time - from.clock.time
        };
        assert!(oldest(splitting) >= 0.5 * MOST_LIVES);
        assert!(oldest(Splits::default()) < 0.5 * MOST_LIVES);
    }

    #[test]
    fn a_split_family_counts_every_generation() {
        let s = Settings {
            glow_kind: 0,
            floor_on: 0,
            burn_secs: 1.0,
            split_chance: 0.5,
            split_count: 4.0,
            split_generations: 2,
            shatter: 0.0,
            grain_trail_rate: 0.0,
            event_on: 0,
            event2_on: 0,
            ..Settings::default()
        };
        let splits = Splits::of(&s, false).unwrap();
        assert_eq!((splits.family(), splits.generations()), (1 + 7 + 49, 2));
        assert_eq!(Splits::default().family(), 1);
        let cracks = Settings {
            shatter: 0.25,
            shatter_fragments: 3.0,
            ..s
        };
        assert_eq!(Splits::of(&cracks, false), Some(splits));
        let cracked = Splits::of(&cracks, true).unwrap();
        let alone = Settings {
            split_generations: 0,
            ..cracks
        };
        let shards = Splits::of(&alone, true).unwrap();
        assert_eq!((cracked.family(), cracked.generations()), (302, 3));
        assert_eq!((shards.family(), shards.generations()), (1 + 7 * 31, 3));
        let sheds = Settings {
            grain_trail_rate: 1.0,
            ..s
        };
        assert_eq!(Splits::of(&sheds, false), None);
    }
}
