use std::sync::Arc;

use lumit_core::model::{Composition, Document};
use lumit_core::time::{CompTime, FrameRate, Rational};
use uuid::Uuid;

use super::{frame::Span, ExportSpec};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Clock {
    grid: FrameRate,
    pub(crate) rate: FrameRate,
    pub(crate) start: Rational,
}

impl Clock {
    pub(super) fn of(comp: &Composition, out_fps: f64, first: usize) -> Option<Self> {
        let own = comp.frame_rate;
        let grid = FrameRate::new(own.num().max(own.den()), own.den()).ok()?;
        let (num, den) = super::fps_rational(out_fps);
        let rate = FrameRate::new(u32::try_from(num).ok()?, u32::try_from(den).ok()?).ok()?;
        let cross = |a: FrameRate, b: FrameRate| u64::from(a.num()) * u64::from(b.den());
        (out_fps != grid.fps() && cross(grid, rate) != cross(rate, grid)).then_some(Self {
            grid,
            rate,
            start: grid.time_of_frame(i64::try_from(first).ok()?).ok()?.0,
        })
    }

    pub(super) fn exact(&self, n: u64) -> Rational {
        i64::try_from(n)
            .ok()
            .and_then(|n| self.rate.time_of_frame(n).ok())
            .and_then(|at| at.0.checked_add(self.start).ok())
            .unwrap_or(self.start)
    }

    pub(super) fn under(&self, n: u64) -> i64 {
        self.grid.frame_at(CompTime(self.exact(n)))
    }

    pub(crate) fn moment(clock: Option<Self>, comp: &Composition, frame: u64) -> f64 {
        clock.map_or_else(
            || comp.frame_rate.seconds_at(frame),
            |clock| clock.exact(frame).to_f64(),
        )
    }
}

pub(crate) fn drawn(
    doc: &Arc<Document>,
    comp_id: Uuid,
    spec: &ExportSpec,
) -> Option<Arc<Document>> {
    let clock = Span::of(doc.comp(comp_id)?, spec).clock?;
    let mut copy = Document::clone(doc);
    copy.comp_mut(comp_id)?.motion_blur.drawn = Some(clock.rate);
    Some(Arc::new(copy))
}
