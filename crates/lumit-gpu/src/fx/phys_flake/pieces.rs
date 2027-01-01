use super::super::phys_draw::StatePick;
use crate::GpuContext;

pub(super) const CHUNK: u32 = 64;
const PIECE: f32 = 4_194_304.0;
const SETUP: f32 = 4_096.0;
const MOST_PIECES: u32 = 1 << 15;
const SHARED: f32 = 200_000_000.0;
const DISCRETE: f32 = 800_000_000.0;

pub(super) fn budget(ctx: &GpuContext) -> f32 {
    #[cfg(any(test, feature = "test-fixtures"))]
    if let Some(cut) = crate::test_support::cut() {
        return cut as f32;
    }
    if ctx.unified_memory {
        SHARED
    } else {
        DISCRETE
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Piece {
    pub(super) first: u32,
    pub(super) count: u32,
    pub(super) bands: u32,
    pub(super) skip: u32,
    pub(super) groups: u32,
}

impl Piece {
    pub(super) fn of(&self, pick: StatePick) -> StatePick {
        StatePick {
            first: self.first,
            count: self.count,
            pieces: [self.bands, self.skip, self.skip + self.groups, 0],
            ..pick
        }
    }
}

struct Run {
    first: u32,
    count: u32,
    bands: u32,
    cost: f32,
}

fn bands(most: f32) -> u32 {
    let wanted = (most / PIECE).ceil().clamp(1.0, MOST_PIECES as f32) as u32;
    wanted.next_power_of_two()
}

fn joined(costs: &[[f32; 2]], slots: u32) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (first, &[sum, most]) in (0..slots).step_by(CHUNK as usize).zip(costs) {
        if sum <= 0.0 {
            continue;
        }
        let count = (slots - first).min(CHUNK);
        let bands = bands(most);
        let cost = sum + SETUP * (count * bands) as f32;
        match runs.last_mut() {
            Some(run) if run.bands == bands && run.first + run.count == first => {
                run.count += count;
                run.cost += cost;
            }
            _ => runs.push(Run {
                first,
                count,
                bands,
                cost,
            }),
        }
    }
    runs
}

pub(super) fn jobs(costs: &[[f32; 2]], slots: u32, budget: f32) -> Vec<Vec<Piece>> {
    let mut out = Vec::new();
    let mut job = Vec::new();
    let mut held = 0.0;
    for run in joined(costs, slots) {
        let groups = run.count * run.bands;
        let each = f64::from(run.cost) / f64::from(groups);
        let mut skip = 0;
        while skip < groups {
            let room = (f64::from(budget - held) / each) as u32;
            if room == 0 && !job.is_empty() {
                out.push(std::mem::take(&mut job));
                held = 0.0;
                continue;
            }
            let some = room.clamp(1, groups - skip);
            job.push(Piece {
                first: run.first,
                count: run.count,
                bands: run.bands,
                skip,
                groups: some,
            });
            held += (each * f64::from(some)) as f32;
            skip += some;
        }
    }
    if !job.is_empty() {
        out.push(job);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_is_drawn_once_and_no_job_holds_more_than_its_share() {
        let mut costs = vec![[64_000.0, 1_000.0]; 100];
        costs[7] = [0.0, 0.0];
        costs[40] = [3.0e9, 2.9e9];
        costs[99] = [9.0e8, 1.0e7];
        let slots = 6_350;
        let budget = 1.0e8;
        let jobs = jobs(&costs, slots, budget);
        assert!(jobs.len() > 30, "{} jobs", jobs.len());
        let mut drawn = std::collections::BTreeMap::<_, u32>::new();
        for job in &jobs {
            let mut cost = 0.0;
            for p in job {
                let run = &costs[(p.first / CHUNK) as usize..];
                let run = &run[..p.count.div_ceil(CHUNK) as usize];
                let whole: f64 = run.iter().map(|c| f64::from(c[0])).sum();
                cost += whole * f64::from(p.groups) / f64::from(p.count * p.bands);
                let at = drawn.entry((p.first, p.count, p.bands)).or_default();
                assert_eq!(*at, p.skip, "pieces follow on");
                *at += p.groups;
            }
            assert!(cost <= f64::from(budget), "{cost} in one job");
        }
        let mut slots_drawn = 0;
        for ((_, count, bands), groups) in drawn {
            assert_eq!(groups, count * bands);
            slots_drawn += count;
        }
        assert_eq!(slots_drawn, slots - CHUNK, "all but the empty chunk");
    }
}
