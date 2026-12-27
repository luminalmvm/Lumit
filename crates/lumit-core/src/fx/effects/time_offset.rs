//! Time offset (docs/impl/node-graph-comp.md §5.2): the node that shows its
//! input at another time.
//!
//! **A node graph's own**, beside the Merge and the Switch: the Compositing
//! category is not offered on a layer stack, where the same idea is a layer's
//! own start offset. The graph walk realises it by lowering the box's input at
//! the shifted time rather than by running a kernel, which is why it has no CPU
//! oracle and no GPU entry.

use crate::fx::{registry::EffectDef, registry::EffectMetadata, schema::EffectSchema};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "time_offset",
    label = "Time offset",
    version = 1,
    category = Compositing,
    cost = Trivial,
    roi = FullFrame,
    matte = false,
)]
pub struct TimeOffset {
    /// How far the input is shifted, in seconds. Positive shows the picture
    /// later in the graph's own clock, negative earlier; keyframeable, so the
    /// shift itself can ramp.
    #[slider(min = -5.0, max = 5.0, default = 0.0, unit = Seconds)]
    pub offset: f32,
}

pub struct TimeOffsetDef;

impl EffectDef for TimeOffsetDef {
    fn schema(&self) -> &'static EffectSchema {
        &<TimeOffset as EffectMetadata>::SCHEMA
    }

    /// It moves the time its input is read at rather than drawing anything, so
    /// the resolve step pushes no op for it.
    fn is_image_op(&self) -> bool {
        false
    }
}
