use super::*;

pub fn layer_copies(layers: &[Layer]) -> Option<Vec<Layer>> {
    if let [one] = layers {
        return Some(vec![layer_copy(one)?]);
    }
    let mut values: Vec<_> = layers
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<_, _>>()
        .ok()?;
    refresh_ids(&mut values, std::iter::empty());
    let mut copies: Vec<Layer> = values
        .into_iter()
        .map(serde_json::from_value)
        .collect::<Result<_, _>>()
        .ok()?;
    fresh_clip_ties(&mut copies, &mut ClipTies::new());
    Some(copies)
}

pub type ClipTies = std::collections::HashMap<Uuid, Uuid>;

pub fn layer_copy_among(layer: &Layer, ties: &mut ClipTies) -> Option<Layer> {
    let mut copy = layer_copy_as_tied(layer, None)?;
    fresh_clip_ties(std::slice::from_mut(&mut copy), ties);
    Some(copy)
}

pub(crate) fn fresh_clip_ties(copies: &mut [Layer], fresh: &mut ClipTies) {
    for copy in copies {
        if let lumit_core::model::LayerKind::Sequence { clips } = &mut copy.kind {
            for clip in clips {
                for id in [&mut clip.link, &mut clip.group].into_iter().flatten() {
                    *id = *fresh.entry(*id).or_insert_with(Uuid::now_v7);
                }
            }
        }
    }
}
