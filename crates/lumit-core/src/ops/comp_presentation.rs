use super::{CompTime, Document, Op, OpError, Uuid};
use crate::model::Composition;

impl Composition {
    pub fn is_timeline(&self) -> bool {
        self.extra.get("timeline").and_then(|v| v.as_bool()) == Some(true)
    }

    pub fn set_timeline(&mut self, timeline: bool) {
        if timeline {
            self.extra.insert("timeline".into(), true.into());
        } else {
            self.extra.remove("timeline");
        }
    }
}

pub(super) fn set_timeline(doc: &mut Document, comp: Uuid, timeline: bool) -> Result<Op, OpError> {
    let c = doc.comp_mut(comp).ok_or(OpError::UnknownComp)?;
    let previous = c.is_timeline();
    c.set_timeline(timeline);
    Ok(Op::SetCompTimeline {
        comp,
        timeline: previous,
    })
}

pub(super) fn set_start(doc: &mut Document, comp: Uuid, start: CompTime) -> Result<Op, OpError> {
    let c = doc.comp_mut(comp).ok_or(OpError::UnknownComp)?;
    let previous = c.start_timecode();
    c.set_start_timecode(start);
    Ok(Op::SetCompStart {
        comp,
        start: previous,
    })
}
