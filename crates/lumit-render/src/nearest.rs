use std::cell::Cell;

use crate::decode::{CompJob, Cut, DecodePool};

pub const NOTHING_NEAR: &str = "no decoded frame to stand in";

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
}

pub struct Scope(bool);

impl Scope {
    #[must_use]
    pub fn new() -> Self {
        Scope(ON.with(|on| on.replace(true)))
    }
}

impl Default for Scope {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        ON.with(|on| on.set(self.0));
    }
}

#[must_use]
pub fn active() -> bool {
    ON.with(Cell::get)
}

pub(crate) fn stand_in(pool: &DecodePool, mut jobs: Vec<CompJob>) -> Result<Vec<CompJob>, String> {
    for job in &mut jobs {
        swap(pool, job)?;
    }
    Ok(jobs)
}

fn swap(pool: &DecodePool, job: &mut CompJob) -> Result<(), String> {
    if !job.slate {
        let near =
            |frame: usize| pool.nearest_held(job.item, frame, job.target_width, &job.channels);
        let own = near(job.source_frame).ok_or(NOTHING_NEAR)?;
        let neighbour_width = job.neighbour_width();
        job.blend = None;
        job.flow = None;
        job.source_frame = own;
        for (_, frame) in &mut job.temporal {
            let held = |width| pool.nearest_held(job.item, *frame, width, &job.channels);
            *frame = held(neighbour_width).unwrap_or(own);
        }
        for sample in &mut job.shutter {
            sample.source_frame = near(sample.source_frame).unwrap_or(own);
            sample.blend = None;
        }
        job.shutter_flow = None;
    }
    for cut in &mut job.cuts {
        match cut {
            Cut::Neighbour(_, clip) | Cut::Moment(_, Some(clip)) | Cut::Under(_, Some(clip)) => {
                swap(pool, clip)?;
            }
            Cut::Moment(_, None) | Cut::Under(_, None) => {}
        }
    }
    Ok(())
}
