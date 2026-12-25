use super::living::MOST_LIVES;
use super::settings::{Settings, HEAT};

const SURE: f64 = 40.0;
const SLACK: f64 = 1e-6;
const LAST_SHATTER: u32 = 2;
const LAST_EVENT: u32 = 3;
const EVENTS_DEEP: f64 = 4.0;
const SEGMENTS: f64 = 6.0;
const CONTACT: u32 = 1;
const KILL: u32 = 3;
const AGAIN: f64 = 0.7;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Family {
    fused: f64,
    deep: u32,
    pieces: f64,
    shards: f64,
    grains: f64,
    events: [f64; 2],
    lasts: f64,
}

fn grown(count: f64, least: u32, each: f64) -> f64 {
    let top = (1.5 * count + 0.5).ceil().max(f64::from(least)) as u32;
    let mut power = each.powi(least as i32);
    let mut out = power;
    for k in least + 1..=top {
        let chance = 1.5 - (f64::from(k) - 0.5) / count + SLACK;
        out += chance.clamp(0.0, 1.0) * power * (each - 1.0);
        power *= each;
    }
    out
}

impl Family {
    #[must_use]
    pub fn of(s: &Settings, span: f64) -> Option<Self> {
        let cold = s.glow_kind == 2 || (s.glow_kind == 1 && s.ember_share <= 0.0);
        let life = f64::from(s.life.max(0.0));
        let own = |l: f32| if l > 0.0 { f64::from(l) } else { life };
        let sheds = s.grain_trail_rate > 0.0;
        let grain = if sheds { own(s.grain_trail_life) } else { 0.0 };
        let fires = [
            (s.event_on, s.event_count, s.event_life),
            (s.event2_on, s.event2_count, s.event2_life),
        ];
        let mut events = [0.0; 2];
        let mut kid = 0.0f64;
        for (event, (on, count, lasts)) in events.iter_mut().zip(fires) {
            if on == 0 || count <= 0.0 {
                continue;
            }
            if on == CONTACT && s.contact != KILL {
                return None;
            }
            *event = f64::from(count.min(64.0));
            kid = kid.max(own(lasts)).max(grain);
        }
        let times = if s.glow_kind == HEAT { 1.0 } else { MOST_LIVES };
        let longest = times * life.max(kid).max(grain) + 2.0 * span;
        let splits = s.split_generations >= 1 && s.split_chance > 0.0 && s.burn_secs > 0.0;
        let count = |on: bool, n: f32| if on { f64::from(n.max(1e-3)) } else { 0.0 };
        let family = Self {
            fused: f64::from(s.split_chance.clamp(0.0, 1.0)),
            deep: s.split_generations.clamp(1, 8) as u32,
            pieces: count(splits, s.split_count),
            shards: count(!cold && s.shatter > 0.0, s.shatter_fragments),
            grains: f64::from(s.grain_trail_rate.max(0.0)) * longest,
            events,
            lasts: times * (life + EVENTS_DEEP * kid + grain) + SEGMENTS * span,
        };
        let sound = [
            family.fused,
            family.pieces,
            family.shards,
            family.grains,
            family.lasts,
        ];
        let sound = sound.iter().chain(&events).all(|v| v.is_finite());
        (sound && family.pieces.max(family.shards) < 1e4).then_some(family)
    }

    #[must_use]
    pub fn lasts(&self) -> f64 {
        self.lasts
    }

    fn grows(&self, each: f64, made: bool) -> f64 {
        let gone = if made { each } else { 1.0 };
        let mut single = [[1.0f64; 4]; 2];
        let mut piece = 1.0f64;
        for g in (0..=self.deep.max(LAST_EVENT) + 2).rev() {
            let mut next = [[1.0f64; 4]; 2];
            let mut whole = 1.0f64;
            for (grain, row) in next.iter_mut().enumerate() {
                for (fired, to) in row.iter_mut().enumerate() {
                    let mut beside = if grain == 0 {
                        ((single[1][0] - 1.0) * self.grains).exp()
                    } else {
                        1.0
                    };
                    for (slot, count) in self.events.iter().enumerate() {
                        let bit = 1usize << slot;
                        if g <= LAST_EVENT && *count > 0.0 && fired & bit == 0 {
                            let kid = single[grain][fired | bit];
                            let odd = 1.0 + count.fract() * (kid - 1.0);
                            beside *= kid.powi(count.trunc() as i32) * odd;
                        }
                    }
                    let mut most = each;
                    if g <= LAST_SHATTER && self.shards > 0.0 {
                        most = most.max(gone * grown(self.shards, 1, single[grain][0]));
                    }
                    *to = beside * most;
                    if grain == 0 && fired == 0 {
                        let fused = match g {
                            0 => self.fused,
                            g if g < self.deep => self.fused * AGAIN,
                            _ => 0.0,
                        };
                        let split = if self.pieces > 0.0 {
                            gone * grown(self.pieces, 2, piece)
                        } else {
                            0.0
                        };
                        whole = beside * (fused * most.max(split) + (1.0 - fused) * most);
                    }
                }
            }
            single = next;
            piece = whole;
        }
        piece
    }

    fn bound(&self, born: f64, made: bool) -> Option<f64> {
        (1..=14)
            .map(|k| {
                let step = 0.5f64.powi(k);
                (born * self.grows(step.exp(), made).ln() + SURE) / step
            })
            .filter(|n| n.is_finite())
            .reduce(f64::min)
    }

    #[must_use]
    pub fn most(&self, born: f64, spare: f64) -> Option<u64> {
        let alive = self.bound(born, false)?;
        let made = self.bound(born, true)?;
        let most = alive.max(made - spare).ceil();
        (0.0..4e9).contains(&most).then_some(most as u64)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::twin::{mix32, unit_float};
    use super::*;

    fn still() -> Settings {
        Settings {
            glow_kind: HEAT,
            life: 1.0,
            burn_secs: 1.0,
            split_chance: 0.0,
            split_count: 4.0,
            split_generations: 2,
            shatter: 0.0,
            shatter_fragments: 3.0,
            grain_trail_rate: 0.0,
            event_on: 0,
            event2_on: 0,
            contact: 0,
            ..Settings::default()
        }
    }

    struct Kin {
        g: u32,
        fused: bool,
        grain: bool,
        fired: usize,
    }

    fn at_worst(f: &Family, born: u32) -> (u64, u64) {
        let mut state = 7u32;
        let mut draw = || {
            state = mix32(state);
            f64::from(unit_float(state))
        };
        let (mut alive, mut made) = (0u64, 0u64);
        let mut all: Vec<Kin> = Vec::new();
        for _ in 0..born {
            all.push(Kin {
                g: 0,
                fused: f.pieces > 0.0 && draw() < f.fused,
                grain: false,
                fired: 0,
            });
            while let Some(p) = all.pop() {
                made += 1;
                let g = p.g + 1;
                let mut kids = |n: u32, grain: bool, fired: usize| {
                    all.extend((0..n).map(|_| Kin {
                        g,
                        fused: false,
                        grain,
                        fired,
                    }));
                };
                if !p.grain && f.grains > 0.0 {
                    let shed = (0..400).filter(|_| draw() < f.grains / 400.0).count();
                    kids(shed as u32, true, 0);
                }
                for (slot, count) in f.events.iter().enumerate() {
                    let bit = 1usize << slot;
                    if p.g <= LAST_EVENT && *count > 0.0 && p.fired & bit == 0 {
                        let more = u32::from(draw() < count.fract());
                        kids(count.trunc() as u32 + more, p.grain, p.fired | bit);
                    }
                }
                let mut number =
                    |n: f64, least: u32| (((draw() + 0.5) * n + 0.5).trunc() as u32).max(least);
                if p.fused {
                    for _ in 0..number(f.pieces, 2) {
                        let fused =
                            g < f.deep && number(1000.0, 0) < 500 + (700.0 * f.fused) as u32;
                        all.push(Kin {
                            g,
                            fused,
                            grain: false,
                            fired: 0,
                        });
                    }
                } else if p.g <= LAST_SHATTER && f.shards > 0.0 {
                    let n = number(f.shards, 1);
                    kids(n, p.grain, 0);
                } else {
                    alive += 1;
                }
            }
        }
        (alive, made)
    }

    #[test]
    fn a_family_at_its_worst_stays_under_the_most_that_can_live() {
        let cases = [
            Settings {
                split_chance: 0.9,
                split_generations: 3,
                ..still()
            },
            Settings {
                split_chance: 0.15,
                split_count: 3.0,
                split_generations: 1,
                shatter: 0.35,
                ..still()
            },
            Settings {
                grain_trail_rate: 8.0,
                ..still()
            },
            Settings {
                event_on: 2,
                event_count: 3.0,
                event2_on: 3,
                event2_count: 1.5,
                ..still()
            },
        ];
        for s in cases {
            let family = Family::of(&s, 1.0 / 24.0).unwrap();
            let (alive, made) = at_worst(&family, 3000);
            let most = family.most(3000.0, f64::INFINITY).unwrap();
            let every = family.most(3000.0, 0.0).unwrap();
            assert!(alive > 3000 && alive <= most, "{alive} of {most}");
            assert!(made <= every && most <= every, "{made} of {every}");
            assert!(most < alive * 3 / 2, "{most} for {alive}");
        }
    }

    #[test]
    fn a_particle_that_bounces_can_fire_without_end() {
        let fires = Settings {
            event_on: 1,
            event_count: 2.0,
            ..still()
        };
        assert_eq!(Family::of(&fires, 0.04), None);
        let killed = Settings {
            contact: KILL,
            ..fires
        };
        assert!(Family::of(&killed, 0.04).is_some());
        let endless = Settings {
            life: f32::INFINITY,
            ..still()
        };
        assert_eq!(Family::of(&endless, 0.04), None);
    }
}
