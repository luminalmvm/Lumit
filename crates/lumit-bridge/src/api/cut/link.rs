use super::*;
use std::collections::HashSet;

impl CompositionReference {
    #[frb(sync)]
    pub fn cut_set_link(
        &self,
        clips: Vec<Uuid>,
        linked: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        self.cut_action(selection::BridgeSelectionEdit::Link { clips, linked })
    }
}

impl Edit<'_> {
    pub(super) fn set_link(&mut self, clips: &[Uuid], linked: bool) -> Cut {
        let picked = self.chosen(clips, false)?;
        let ids: HashSet<_> = picked.into_iter().collect();
        let mut old = HashSet::new();
        let mut video = 0;
        let mut audio = 0;
        for row in &self.rows {
            for clip in row.clips.iter().filter(|clip| ids.contains(&clip.id)) {
                old.extend(clip.link);
                if row.audio_only {
                    audio += 1;
                } else {
                    video += 1;
                }
            }
        }
        if linked && (video != 1 || audio == 0 || !old.is_empty()) {
            return Err(BridgeCutResult::WrongLayer.into());
        }
        if !linked && old.is_empty() {
            return Err(BridgeCutResult::Nothing.into());
        }
        let link = linked.then(Uuid::now_v7);
        for row in &mut self.rows {
            for i in 0..row.clips.len() {
                let clip = &row.clips[i];
                let change = if linked {
                    ids.contains(&clip.id)
                } else {
                    clip.link.is_some_and(|id| old.contains(&id))
                };
                if change {
                    if row.locked {
                        return Err(Stop::Locked(row.id));
                    }
                    let clip = &mut row.clips[i];
                    clip.link = link;
                    clip.linked_by_user = linked;
                }
            }
        }
        Ok(())
    }
}
