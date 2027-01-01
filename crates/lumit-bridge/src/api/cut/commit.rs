use super::*;
use lumit_core::store::commit::PendingEdit;

#[frb(ignore)]
pub(super) enum Stop {
    Locked(Uuid),
    Refused(BridgeCutResult),
    Failed(BridgeError),
}

impl From<BridgeCutResult> for Stop {
    fn from(why: BridgeCutResult) -> Self {
        Stop::Refused(why)
    }
}

impl From<BridgeError> for Stop {
    fn from(error: BridgeError) -> Self {
        match error {
            BridgeError::OpError(lumit_core::ops::OpError::NestingLoop) => {
                Stop::Refused(BridgeCutResult::NestingLoop)
            }
            other => Stop::Failed(other),
        }
    }
}

impl From<TimeError> for Stop {
    fn from(_: TimeError) -> Self {
        Stop::Failed(BridgeError::InvalidTime)
    }
}

#[frb(ignore)]
pub(super) fn publish(of: &CompositionReference, pending: PendingEdit) -> Cut<u64> {
    let project = of.project()?;
    let project = project.write().map_err(|_| BridgeError::WriteFailed)?;
    let (_, revision) = project
        .store
        .commit_edit(pending)
        .ok_or(BridgeCutResult::Stale)?;
    Ok(revision)
}

impl Edit<'_> {
    pub(super) fn prepare(mut self) -> Cut<(PendingEdit, sequence::ownership::Divisions)> {
        let base = self.base.take().ok_or(BridgeError::WriteFailed)?;
        let over = || PendingEdit::over(base.clone(), self.revision);
        let mut pending = self.brought.take().unwrap_or_else(over);
        let (op, divisions) = self.planned(&base)?;
        if let Some(op) = op {
            pending = pending.stage(op).map_err(BridgeError::OpError)?;
        }
        Ok((pending, divisions))
    }

    pub(super) fn commit(self) -> Cut {
        let of = self.of;
        let (pending, _) = self.prepare()?;
        publish(of, pending).map(|_| ())
    }

    pub(super) fn batch(
        self,
        doc: &std::sync::Arc<lumit_core::model::Document>,
    ) -> Cut<Option<Op>> {
        Ok(self.planned(doc)?.0)
    }

    fn planned(
        mut self,
        doc: &std::sync::Arc<lumit_core::model::Document>,
    ) -> Cut<(Option<Op>, sequence::ownership::Divisions)> {
        self.divisions
            .connect(&self.comp, &mut self.rows, &mut self.first)?;
        place::adjustment::validate(&self.rows)?;
        self.settle_transitions()?;
        let original = doc.comp(self.comp.id).ok_or(BridgeError::InvalidComp)?;
        let grown = if original.automatic_duration() {
            None
        } else {
            self.grown()?
        };
        let plan = sequence::edit::Plan {
            comp: self.comp,
            rows: self.rows,
            first: self.first,
            carried: self.carried,
            gone: self.gone,
        };
        let mut op = plan.batch_with_ripple(original, self.ripple_keys)?;
        // A composition has a fixed length, and a clip past its end would be
        // out of sight. So it grows to the last clip's end, on to the next
        // whole frame, in the same batch and so the same undo step. It is
        // never shortened, and its work area is left as it stands.
        if let (Some(Op::Batch { ops }), Some(end)) = (&mut op, grown) {
            ops.push(Op::SetCompSettings {
                comp: original.id,
                name: original.name.clone(),
                width: original.width,
                height: original.height,
                frame_rate: original.frame_rate,
                duration: lumit_core::time::Duration(end),
                background: original.background,
            });
        }
        let op = op.map(|op| crate::freed::over(self.of.project_id(), doc, op));
        Ok((op.transpose()?, self.divisions))
    }
}

impl From<sequence::edit::EditError> for Stop {
    fn from(error: sequence::edit::EditError) -> Self {
        use sequence::edit::EditError;
        match error {
            EditError::Time(error) => error.into(),
            EditError::NotSequence => BridgeError::NotSequence.into(),
            EditError::MissingLayer => BridgeError::InvalidLayer.into(),
            EditError::Locked(id) => Stop::Locked(id),
            EditError::Empty => BridgeCutResult::Nothing.into(),
            EditError::Stale => BridgeCutResult::Stale.into(),
        }
    }
}
