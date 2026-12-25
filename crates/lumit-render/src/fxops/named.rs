use super::LayerInput;
use lumit_core::fx::points::PointsStream;

impl LayerInput {
    pub(super) fn feed(&self, h: &mut blake3::Hasher) {
        match self {
            LayerInput::Absent => h.update(b"absent/"),
            LayerInput::ThisLayer => h.update(b"this-layer/"),
            LayerInput::EffectOutput(from) => h.update(b"from/").update(from.as_bytes()),
            LayerInput::EffectKey(from) => h.update(b"key/").update(from.as_bytes()),
            LayerInput::Named(_, name) => h.update(b"named/").update(&name.to_le_bytes()),
            LayerInput::Several(list) => {
                list.iter().for_each(|(l, _)| l.feed(h));
                h
            }
            LayerInput::Texture(_)
            | LayerInput::Depth(..)
            | LayerInput::Part(..)
            | LayerInput::Late => h,
        };
    }
}

pub(super) fn columns(streams: &[PointsStream], h: &mut blake3::Hasher) {
    for column in streams.iter().flat_map(|s| &s.named) {
        h.update(column.name.as_bytes());
        for v in column.values.as_flattened() {
            h.update(&v.to_le_bytes());
        }
    }
}
