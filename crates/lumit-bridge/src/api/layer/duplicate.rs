use super::*;
use lumit_core::model::LayerKind;
use std::collections::BTreeMap;

impl LayerReference {
    /// Copy this layer, inserting the copy directly above the original.
    ///
    /// The copy is a fresh layer with fresh effect ids, not a second reference
    /// to the same one: two layers sharing an id would make every op that names
    /// a layer ambiguous.
    #[frb(sync)]
    pub fn duplicate(&self) -> Result<LayerReference, BridgeError> {
        let mut copy = self.item()?;
        let comp = self.composition()?;
        let index = comp
            .layers
            .iter()
            .position(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;

        copy.id = Uuid::now_v7();
        if let LayerKind::Sequence { clips } = &mut copy.kind {
            let mut links = BTreeMap::new();
            let mut groups = BTreeMap::new();
            for clip in clips {
                let mut next = clip.duplicate();
                next.link = clip
                    .link
                    .map(|id| *links.entry(id).or_insert_with(Uuid::now_v7));
                next.group = clip
                    .group
                    .map(|id| *groups.entry(id).or_insert_with(Uuid::now_v7));
                *clip = next;
            }
        }
        copy.name = format!("{} copy", copy.name);
        for effect in &mut copy.effects {
            effect.id = Uuid::now_v7();
        }
        lumit_core::grade::versions::respawn(&mut copy.grade_versions);
        // It isn't pointed *at* as its original was, but keeps what that points at.
        let new_id = copy.id;
        lumit_render::passes::follow_copy(&*self.document()?, &self.item()?, &mut copy);

        self.commit(lumit_core::ops::Op::AddLayer {
            comp: self.comp_id,
            index,
            layer: Box::new(copy),
        })?;
        Ok(LayerReference::new(self.project_id, self.comp_id, new_id))
    }
}
