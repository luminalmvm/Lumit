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
    fresh_clip_ties(&mut copies);
    Some(copies)
}

pub(crate) fn fresh_clip_ties(copies: &mut [Layer]) {
    let mut fresh = std::collections::HashMap::new();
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
