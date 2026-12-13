use super::*;

impl CutMovePreview {
    pub(crate) fn stage(
        &self,
        document: &mut lumit_core::model::Document,
    ) -> Result<(), BridgeError> {
        let comp = document
            .comp(self.comp.id)
            .ok_or(BridgeError::InvalidComp)?
            .clone();
        let op = Edit::from_comp(&self.comp, comp)
            .and_then(|edit| {
                edit.move_by(
                    &self.clips,
                    self.grabbed,
                    self.by_frames,
                    self.target.clone(),
                    self.linked,
                    self.copy,
                    self.how.clone(),
                )
            })
            .and_then(|edit| edit.batch(document));
        match op {
            Ok(Some(op)) => {
                lumit_core::ops::apply(document, &op).map_err(BridgeError::OpError)?;
            }
            Ok(None) | Err(Stop::Refused(_) | Stop::Locked(_)) => {}
            Err(Stop::Failed(error)) => return Err(error),
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn overwrite_preview_matches_the_committed_move() -> Result<(), BridgeError> {
    let (_project, comp, track, length) = crate::api::tests::cut_row(2);
    let before = track.get_clips()?;
    let grabbed = before[1].id;
    let how = BridgeCutMove {
        ripple: false,
        overlap: false,
        transition: None,
        nudge_ticks: 0,
    };
    let preview = CutMovePreview {
        comp: comp.clone(),
        frame: 0,
        scale: 1.0,
        clips: vec![grabbed],
        grabbed,
        by_frames: -length / 2,
        target: None,
        linked: false,
        copy: false,
        how: how.clone(),
    };
    let mut staged = (*comp.document()?).clone();
    preview.stage(&mut staged)?;
    let staged_kind = &staged.comp(comp.id).ok_or(BridgeError::InvalidComp)?.layers[0].kind;
    assert_eq!(track.get_clips()?, before);

    let committed = comp.cut_move(vec![grabbed], grabbed, -length / 2, None, false, how)?;
    assert_eq!(committed, BridgeCutResult::Done);
    assert_eq!(*staged_kind, comp.composition()?.layers[0].kind,);
    assert_eq!(track.get_clips()?[0].end_frame, length / 2);
    Ok(())
}
