use super::*;
use lumit_core::model::Document;
use std::sync::Arc;

impl EditPreview {
    pub(crate) fn stage(
        self,
        base: Arc<Document>,
        revision: u64,
    ) -> Result<Option<Document>, BridgeError> {
        if revision != self.revision {
            return Ok(None);
        }
        let action = match self.action {
            FrameEdit::Selection(action) => action,
            FrameEdit::Properties(document) => return Ok(Some(Arc::unwrap_or_clone(document))),
        };
        let plan = Edit::over(&self.comp, base.clone(), revision)
            .and_then(|edit| edit.propose(action, Some(self.revision)))
            .and_then(Edit::prepare);
        let snapshot = match plan {
            Ok((pending, _)) => pending.snapshot(),
            Err(Stop::Refused(_) | Stop::Locked(_)) => base.clone(),
            Err(Stop::Failed(error)) => return Err(error),
        };
        drop(base);
        let document = Arc::unwrap_or_clone(snapshot);
        Ok(Some(document))
    }
}

#[cfg(test)]
#[test]
fn preview_matches_the_committed_edit_and_does_not_survive_a_revision() -> Result<(), BridgeError> {
    let (_project, comp, track, length) = crate::api::tests::cut_row(2);
    let grabbed = track.get_clips()?[1].id;
    let move_it = || BridgeSelectionEdit::Move {
        clips: vec![grabbed],
        grabbed,
        by_frames: -length / 2,
        target: None,
        linked: false,
        copy: false,
        how: BridgeCutMove {
            ripple: false,
            overlap: false,
            transition: None,
            nudge_ticks: 0,
        },
    };
    let snapshot = || -> Result<_, BridgeError> {
        Ok(comp
            .project()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot_and_revision())
    };
    let preview = |revision, action| EditPreview {
        comp: comp.clone(),
        frame: 0,
        scale: 1.0,
        revision,
        action: FrameEdit::Selection(action),
    };
    let (base, rev) = snapshot()?;
    let compare = |revision, action: &dyn Fn() -> BridgeSelectionEdit| -> Result<(), BridgeError> {
        let (base, current) = snapshot()?;
        let before = track.get_clips()?;
        let staged = preview(revision, action())
            .stage(base, current)?
            .ok_or(BridgeError::ReadFailed)?;
        let staged_kind = &staged.comp(comp.id).ok_or(BridgeError::InvalidComp)?.layers[0].kind;
        assert_eq!(track.get_clips()?, before);
        let committed = comp.edit_selection(action(), Some(revision))?;
        assert_eq!(committed.result, BridgeCutResult::Done);
        assert_eq!(*staged_kind, comp.composition()?.layers[0].kind);
        Ok(())
    };
    compare(rev, &move_it)?;
    let (next, rev2) = snapshot()?;
    assert!(!Arc::ptr_eq(&base, &next));
    assert_eq!(track.get_clips()?[0].end_frame, length / 2);
    assert!(preview(rev, move_it()).stage(next.clone(), rev2)?.is_none());
    assert_eq!(
        comp.edit_selection(move_it(), Some(rev))?.result,
        BridgeCutResult::Stale
    );
    assert!(Arc::ptr_eq(&next, &snapshot()?.0));
    compare(rev2, &|| BridgeSelectionEdit::Trim {
        clip: grabbed,
        start_frame: length / 2 + 1,
        end_frame: length + length / 2,
        ripple: true,
        linked: false,
        overlap: false,
        transition: None,
    })?;
    compare(snapshot()?.1, &|| BridgeSelectionEdit::Slip {
        clip: grabbed,
        by_frames: -1,
        linked: false,
    })?;
    compare(snapshot()?.1, &|| BridgeSelectionEdit::Stretch {
        clips: vec![grabbed],
        frames: length / 2,
        from_start: false,
        linked: false,
        ripple: false,
    })?;
    Ok(())
}
