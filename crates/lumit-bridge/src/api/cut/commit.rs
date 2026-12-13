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
pub(super) fn publish(of: &CompositionReference, pending: PendingEdit) -> Cut {
    let project = of.project()?;
    let project = project.write().map_err(|_| BridgeError::WriteFailed)?;
    project
        .store
        .commit_edit(pending)
        .ok_or(BridgeCutResult::Stale)?;
    Ok(())
}

impl Edit<'_> {
    pub(super) fn prepare(mut self) -> Cut<(PendingEdit, sequence::ownership::Divisions)> {
        let base = self.base.take().ok_or(BridgeError::WriteFailed)?;
        let divisions = std::mem::take(&mut self.divisions);
        let mut pending = PendingEdit::over(base.clone(), self.revision);
        if let Some(op) = self.batch(&base)? {
            pending = pending.stage(op).map_err(BridgeError::OpError)?;
        }
        Ok((pending, divisions))
    }

    pub(super) fn commit(self) -> Cut {
        let of = self.of;
        let (pending, _) = self.prepare()?;
        publish(of, pending)
    }

    pub(super) fn batch(mut self, doc: &lumit_core::model::Document) -> Cut<Option<Op>> {
        place::adjustment::validate(&self.rows)?;
        self.settle_transitions()?;
        let original = doc.comp(self.comp.id).ok_or(BridgeError::InvalidComp)?;
        let plan = sequence::edit::Plan {
            comp: self.comp,
            rows: self.rows,
            first: self.first,
            carried: self.carried,
            gone: self.gone,
        };
        Ok(plan.batch(original)?)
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
