//! A clip's audio streams in the Cut workspace: which a clip plays, and the
//! edits that put each on a sound row of its own or back on one clip.

use super::*;

use sequence::edit::streams::Change;

impl CompositionReference {
    #[frb(ignore)]
    pub(crate) fn layer_streams(&self, layer: Uuid, change: Change) -> Result<bool, BridgeError> {
        let result = cut(self, |edit| {
            let r = edit.row_of(layer).ok_or(BridgeCutResult::Nothing)?;
            let clips = edit.rows[r]
                .clips
                .iter()
                .map(|clip| clip.id)
                .collect::<Vec<_>>();
            edit.streams(&clips, change)
        })?;
        Ok(result == BridgeCutResult::Done)
    }
}

impl Edit<'_> {
    pub(super) fn streams(mut self, clips: &[Uuid], change: Change) -> Cut {
        let file = self
            .of
            .project()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .path
            .clone();
        let doc = self.base.as_ref().ok_or(BridgeError::InvalidComp)?;
        change.apply(&self.comp, &mut self.rows, &mut self.gone, clips, |item| {
            let Some(ProjectItem::Footage(f)) = doc.item(item) else {
                return Vec::new();
            };
            let streams = crate::streams::at(file.as_deref(), f);
            (0..streams.len() as u32)
                .map(|p| crate::streams::split_name(&f.name, p, &streams))
                .collect()
        })?;
        self.commit()
    }
}
