use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use lumit_core::model::CameraPose;
use lumit_core::track::{CameraSolveStore, SolvedRange};
use uuid::Uuid;

use super::{Solved, Store};

type Held = HashMap<Uuid, Vec<Arc<Solved>>>;

fn held() -> &'static RwLock<Held> {
    static HELD: OnceLock<RwLock<Held>> = OnceLock::new();
    HELD.get_or_init(|| {
        lumit_core::track::use_solve_store(&Store);
        RwLock::default()
    })
}

fn away(solved: &Solved, frame: i64) -> i64 {
    let before = solved.first_frame.saturating_sub(frame);
    before.max(frame.saturating_sub(solved.last_frame)).max(0)
}

pub(super) fn nearest(media: Uuid, frame: i64) -> Option<Arc<Solved>> {
    let held = held().read().ok()?;
    let solves = held.get(&media)?.iter();
    solves.min_by_key(|s| away(s, frame)).cloned()
}

pub(super) fn put(media: Uuid, solved: Solved) {
    if let Ok(mut held) = held().write() {
        let solves = held.entry(media).or_default();
        solves.retain(|s| s.last_frame < solved.first_frame || s.first_frame > solved.last_frame);
        solves.push(Arc::new(solved));
    }
}

pub(super) fn retain(keep: impl Fn(&Uuid) -> bool) {
    if let Ok(mut held) = held().write() {
        held.retain(|id, _| keep(id));
    }
}

impl CameraSolveStore for Store {
    fn solved_range(&self, media: Uuid, at: f64) -> Option<SolvedRange> {
        let fps = held().read().ok()?.get(&media)?.first()?.fps;
        let solved = nearest(media, lumit_core::pixels::nearest_frame(at, fps) as i64)?;
        Some(SolvedRange {
            fps: solved.fps,
            first_frame: solved.first_frame,
            last_frame: solved.last_frame,
        })
    }

    fn solved_pose(&self, media: Uuid, frame: i64) -> Option<CameraPose> {
        nearest(media, frame)?.pose(frame)
    }
}
