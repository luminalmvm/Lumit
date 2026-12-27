use super::RenderCompRequestWithPreview;
use crate::api::BridgeError;
use lumit_core::model::{Composition, Document, LayerKind, ProjectItem};
use lumit_core::sequence::{ownership::count_uses, ClipSource};
use uuid::Uuid;

pub(super) struct Preview {
    host: Uuid,
    row: Uuid,
    clip: Uuid,
    original: Composition,
}

impl Preview {
    pub(super) fn begin(
        doc: &Document,
        request: &RenderCompRequestWithPreview,
    ) -> Result<(i64, Option<Self>), BridgeError> {
        let frame = i64::try_from(request.frame).map_err(|_| BridgeError::InvalidTime)?;
        let Some((row, clip)) = request.occurrence else {
            return Ok((frame, None));
        };
        let target = request.layer.as_ref().ok_or(BridgeError::InvalidLayer)?;
        let host = request.comp.id();
        let (source, timing) = crate::api::cut::place::timeline::nested(doc, host, row, clip)?;
        if target.comp_id() != source.id
            || target.project_id() != request.comp.project_id()
            || !source.layers.iter().any(|l| l.id == target.id())
        {
            return Err(BridgeError::StaleEdit);
        }
        let private = (count_uses(doc, source.id, true, 2) > 1).then(|| Self {
            host,
            row,
            clip,
            original: source.clone(),
        });
        Ok((timing.source_frame(frame)?, private))
    }

    pub(super) fn finish(self, doc: &mut Document) -> Result<(), BridgeError> {
        let original = self.original;
        let source = original.id;
        let mut changed = std::mem::replace(
            doc.comp_mut(source).ok_or(BridgeError::InvalidComp)?,
            original,
        );
        let copy = Uuid::now_v7();
        changed.id = copy;
        lumit_render::passes::fresh_ids_keeping_parts(doc, std::slice::from_mut(&mut changed))
            .ok_or(BridgeError::InvalidComp)?;
        let row = doc
            .comp_mut(self.host)
            .and_then(|c| c.layers.iter_mut().find(|l| l.id == self.row))
            .ok_or(BridgeError::InvalidLayer)?;
        match &mut row.kind {
            LayerKind::Precomp { comp } if *comp == source => *comp = copy,
            LayerKind::Sequence { clips } => {
                let clip = clips
                    .iter_mut()
                    .find(|c| c.id == self.clip)
                    .ok_or(BridgeError::InvalidLayer)?;
                match clip.source {
                    ClipSource::Comp(id) if id == source => clip.source = ClipSource::Comp(copy),
                    ClipSource::Adjustment if clip.adjustment_coverage == Some(source) => {
                        clip.adjustment_coverage = Some(copy);
                    }
                    _ => return Err(BridgeError::StaleEdit),
                }
            }
            _ => return Err(BridgeError::InvalidLayer),
        }
        doc.items.push(ProjectItem::Composition(changed.into()));
        Ok(())
    }
}
