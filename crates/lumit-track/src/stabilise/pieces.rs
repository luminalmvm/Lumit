use lumit_core::stabilise::analysis::{pack_agreed, Analysis, Run, Step};
use lumit_core::stabilise::motion::{agree_px, close_px};
use serde::{Deserialize, Serialize};

use super::{fit_step, layers, links, readout, to_layer, ways, Shape, StabiliseError, Walk};
use crate::TrackSet;

pub const PIECE: usize = 128;

pub const LEAD: usize = 1;

const LEAST: usize = 32;

const IDS: u32 = 1 << 14;

const JOIN_PX: f64 = 1.0;

#[must_use]
pub fn count(clip: usize) -> usize {
    let steps = clip.saturating_sub(1);
    let whole = steps / PIECE;
    (whole + usize::from(steps % PIECE >= LEAST)).max(1)
}

#[must_use]
pub fn frames_of(piece: usize, clip: usize) -> (usize, usize) {
    let last = clip.saturating_sub(1);
    let end = if piece + 1 >= count(clip) {
        last
    } else {
        ((piece + 1) * PIECE).min(last)
    };
    ((piece * PIECE).min(last), end)
}

#[must_use]
pub fn covering((from, to): (usize, usize), clip: usize) -> (usize, usize) {
    let last = count(clip) - 1;
    let first = (from / PIECE).min(last);
    (first, (to.saturating_sub(1) / PIECE).clamp(first, last))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Way {
    cover: f64,
    step: Step,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct StepWays {
    seen: u32,
    cut: bool,
    ways: Vec<Way>,
    links: [[Option<f64>; layers::MOST]; layers::MOST],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Followed {
    id: u32,
    first: u32,
    points: Vec<[f32; 2]>,
    read: [Vec<u8>; layers::MOST],
}

impl Followed {
    fn last(&self) -> u32 {
        self.first + (self.points.len() as u32).saturating_sub(1)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    index: u32,
    first: i64,
    pub frames: u32,
    steps: Vec<StepWays>,
    runs: Vec<Followed>,
    head: Vec<Vec<u32>>,
    tail: Vec<Vec<u32>>,
}

impl Piece {
    #[must_use]
    pub fn is_sound(&self) -> bool {
        self.frames >= 2
            && self.steps.len() == self.frames as usize - 1
            && self.steps.iter().all(|s| s.ways.len() <= layers::MOST)
            && self.runs.windows(2).all(|w| w[0].id < w[1].id)
            && self.runs.iter().all(|r| {
                r.id < IDS
                    && !r.points.is_empty()
                    && u64::from(r.first) + r.points.len() as u64 <= u64::from(self.frames)
                    && r.points.iter().flatten().all(|v| v.is_finite())
            })
    }
}

pub fn measure(
    set: &TrackSet,
    shape: &Shape,
    jumps: &[bool],
    index: usize,
    (first, end): (i64, i64),
    stop: &dyn Fn() -> bool,
) -> Result<Piece, StabiliseError> {
    if end <= first {
        return Err(StabiliseError::TooShort);
    }
    let from = shape.decoded_from.min(first);
    let s = shape.scale;
    let around = (agree_px(s), close_px(s));
    let layer = [f64::from(shape.width), f64::from(shape.height)];
    let found = ways(set, (from, end), shape.decoded_from, jumps, stop)?;
    let lead = usize::try_from(first - from).unwrap_or(0);

    let mut steps = Vec::with_capacity(found.found.len());
    let mut read: Vec<[Vec<u32>; layers::MOST]> = Vec::with_capacity(found.found.len());
    let mut walk = Walk::new(set.tracks());
    for (k, f) in (from..end).enumerate() {
        if stop() {
            return Err(StabiliseError::Cancelled);
        }
        let pts = walk.step(f);
        if k < lead {
            continue;
        }
        let (seen, cut) = found.seen_by.get(k).copied().unwrap_or((0, false));
        let mut took: [Vec<u32>; layers::MOST] = Default::default();
        let mut out = Vec::new();
        for (way, took) in found.found[k].iter().zip(&mut took) {
            let step = match fit_step(&pts, &way.members, (s, layer), around) {
                Some((step, read)) => {
                    *took = read;
                    Step { seen, ..step }
                }
                None => Step {
                    seen,
                    ..Step::STILL
                },
            };
            out.push(Way {
                cover: way.cover,
                step,
            });
        }
        steps.push(StepWays {
            seen,
            cut,
            ways: out,
            links: found.share.get(k).copied().unwrap_or_default(),
        });
        read.push(took);
    }

    let mut runs = Vec::new();
    let mut named = std::collections::HashMap::new();
    for track in set.tracks() {
        let (born, died) = (track.first_frame().max(first), track.last_frame().min(end));
        if track.points.len() < 2 || died <= born || runs.len() >= IDS as usize {
            continue;
        }
        let id = runs.len() as u32;
        named.insert(track.id, id);
        let points: Vec<[f32; 2]> = (born..=died)
            .filter_map(|f| track.point_at(f))
            .map(|p| {
                let q = to_layer([p.x, p.y], s);
                [q[0] as f32, q[1] as f32]
            })
            .collect();
        let start = usize::try_from(born - first).unwrap_or(0);
        let read = std::array::from_fn(|way| {
            let flags: Vec<bool> = (0..points.len().saturating_sub(1))
                .map(|k| {
                    read.get(start + k)
                        .is_some_and(|r| r[way].binary_search(&track.id).is_ok())
                })
                .collect();
            pack_agreed(&flags)
        });
        runs.push(Followed {
            id,
            first: start as u32,
            points,
            read,
        });
    }
    let members = |k: usize| -> Vec<Vec<u32>> {
        found.found.get(k).map_or_else(Vec::new, |l| {
            l.iter()
                .map(|way| {
                    (way.members.iter())
                        .filter_map(|id| named.get(id).copied())
                        .collect()
                })
                .collect()
        })
    };
    Ok(Piece {
        index: u32::try_from(index).map_err(|_| StabiliseError::TooShort)?,
        first,
        frames: u32::try_from(end - first + 1).map_err(|_| StabiliseError::TooShort)?,
        steps,
        runs,
        head: members(lead),
        tail: members(found.found.len().saturating_sub(1)),
    })
}

fn joins(before: &Piece, after: &Piece, within: f64) -> Vec<(u32, u32, [f32; 2])> {
    let end = before.frames.saturating_sub(1);
    let ending: Vec<(u32, [f32; 2])> = (before.runs.iter())
        .filter(|r| r.last() == end)
        .filter_map(|r| Some((r.id, *r.points.last()?)))
        .collect();
    let starting: Vec<(u32, [f32; 2])> = (after.runs.iter())
        .filter(|r| r.first == 0)
        .filter_map(|r| Some((r.id, *r.points.first()?)))
        .collect();
    let nearest = |p: [f32; 2], of: &[(u32, [f32; 2])]| {
        of.iter()
            .map(|&(id, q)| (f64::from(p[0] - q[0]).hypot(f64::from(p[1] - q[1])), id))
            .filter(|&(d, _)| d <= within)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, id)| id)
    };
    ending
        .iter()
        .filter_map(|&(a, p)| {
            let b = nearest(p, &starting)?;
            let q = starting[starting.binary_search_by_key(&b, |s| s.0).ok()?].1;
            (nearest(q, &ending) == Some(a)).then_some((a, b, [p[0] - q[0], p[1] - q[1]]))
        })
        .collect()
}

fn across(before: &Piece, after: &Piece, joined: &[(u32, u32, [f32; 2])]) -> super::Links {
    let renamed = |id: u32| joined.iter().find(|j| j.1 == id).map_or(IDS + id, |j| j.0);
    let sorted = |mut ids: Vec<u32>| {
        ids.sort_unstable();
        ids
    };
    let end = before.frames.saturating_sub(1);
    let then: Vec<u32> = (before.runs.iter())
        .filter(|r| r.last() == end)
        .map(|r| r.id)
        .collect();
    let now = sorted(
        (after.runs.iter())
            .filter(|r| r.first == 0)
            .map(|r| renamed(r.id))
            .collect(),
    );
    let layer = |members: Vec<u32>| layers::Layer {
        members,
        cover: 0.0,
    };
    let was: Vec<_> = before.tail.iter().cloned().map(layer).collect();
    let is: Vec<_> = (after.head.iter())
        .map(|m| layer(sorted(m.iter().map(|&id| renamed(id)).collect())))
        .collect();
    links(&is, &was, (&now, &then))
}

pub type Joined = (Analysis, Vec<(u32, u32)>);

pub fn join(
    pieces: &[&Piece],
    shape: &Shape,
    stop: &dyn Fn() -> bool,
) -> Result<Joined, StabiliseError> {
    let start = pieces.first().ok_or(StabiliseError::TooShort)?;
    let (mut found, mut share) = (Vec::new(), Vec::new());
    let mut merged: Vec<(Run, [Vec<bool>; layers::MOST])> = Vec::new();
    let mut names: Vec<(u32, u32)> = Vec::new();
    let mut open: std::collections::HashMap<u32, (usize, [f32; 2])> = Default::default();
    let mut frames = 1u32;
    for (n, piece) in pieces.iter().enumerate() {
        if stop() {
            return Err(StabiliseError::Cancelled);
        }
        let before = n.checked_sub(1).and_then(|n| pieces.get(n));
        let joined = before.map_or_else(Vec::new, |b| joins(b, piece, JOIN_PX * shape.scale));
        for (k, step) in piece.steps.iter().enumerate() {
            found.push(
                (step.ways.iter())
                    .map(|w| layers::Layer {
                        members: Vec::new(),
                        cover: w.cover,
                    })
                    .collect::<Vec<_>>(),
            );
            share.push(match before {
                Some(b) if k == 0 => across(b, piece, &joined),
                _ if k == 0 => Default::default(),
                _ => step.links,
            });
        }
        let base = piece.index.saturating_mul(IDS);
        let offset = frames - 1;
        let mut still = std::collections::HashMap::new();
        for run in &piece.runs {
            let flags = |way: usize| {
                (0..run.points.len().saturating_sub(1)).map(move |k| {
                    (run.read[way].get(k / 8)).is_some_and(|b| b & (1 << (k % 8)) != 0)
                })
            };
            let onto = joined
                .iter()
                .find(|j| j.1 == run.id)
                .and_then(|j| Some((*open.get(&j.0)?, j.2)));
            let (at, by) = match onto {
                Some(((at, by), slid)) => {
                    let by = [by[0] + slid[0], by[1] + slid[1]];
                    let (whole, read) = &mut merged[at];
                    whole.points.extend(
                        run.points
                            .iter()
                            .skip(1)
                            .map(|p| [p[0] + by[0], p[1] + by[1]]),
                    );
                    for (way, read) in read.iter_mut().enumerate() {
                        read.extend(flags(way));
                    }
                    names.push((base + run.id, whole.id));
                    (at, by)
                }
                None => {
                    merged.push((
                        Run {
                            id: base + run.id,
                            first: offset + run.first,
                            points: run.points.clone(),
                            agreed: Vec::new(),
                        },
                        std::array::from_fn(|way| flags(way).collect()),
                    ));
                    (merged.len() - 1, [0.0; 2])
                }
            };
            if run.last() + 1 == piece.frames {
                still.insert(run.id, (at, by));
            }
        }
        open = still;
        frames = offset + piece.frames;
    }

    let chosen = layers::choose(&found, &share, stop).ok_or(StabiliseError::Cancelled)?;
    let steps: Vec<Step> = (pieces.iter().flat_map(|p| &p.steps))
        .zip(&chosen)
        .map(|(step, pick)| {
            pick.and_then(|i| step.ways.get(i)).map_or(
                Step {
                    seen: step.seen,
                    cut: step.cut,
                    ..Step::STILL
                },
                |w| w.step,
            )
        })
        .collect();
    let mut runs: Vec<Run> = merged
        .into_iter()
        .map(|(mut run, read)| {
            let flags: Vec<bool> = (0..run.points.len().saturating_sub(1))
                .map(|k| {
                    chosen
                        .get(run.first as usize + k)
                        .copied()
                        .flatten()
                        .and_then(|way| read.get(way)?.get(k).copied())
                        .unwrap_or(false)
                })
                .collect();
            run.agreed = pack_agreed(&flags);
            run
        })
        .collect();
    if runs.is_empty() {
        return Err(StabiliseError::TooShort);
    }
    runs.sort_unstable_by_key(|r| r.id);
    names.sort_unstable();
    let layer = [f64::from(shape.width), f64::from(shape.height)];
    let readout = readout::readout(&steps, &runs, layer, shape.scale, stop)?;
    Ok((
        Analysis {
            fps: shape.fps,
            rate_scale: shape.rate_scale,
            width: shape.width,
            height: shape.height,
            scale: shape.scale,
            first: start.first,
            frames,
            asked: shape.asked.max(frames),
            steps,
            runs,
            readout,
        },
        names,
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
