use flutter_rust_bridge::frb;
use lumit_core::anim::Property;
use lumit_core::model::Layer;
use lumit_core::sequence::Clip;
use lumit_core::time::Rational;
use uuid::Uuid;

use crate::api::effect::BridgeScalar;
use crate::api::layer::LayerReference;
use crate::api::BridgeError;

#[frb(ignore)]
pub(crate) fn clip_zero(layer: &Layer, clip: &Clip) -> Rational {
    layer
        .start_offset
        .0
        .checked_add(clip.place_start)
        .unwrap_or(clip.place_start)
}

impl LayerReference {
    #[frb(sync)]
    pub fn set_clip_gain(&self, clip: Uuid, db: f64) -> Result<(), BridgeError> {
        if !db.is_finite() {
            return Err(BridgeError::InvalidTime);
        }
        let (mut clips, index) = self.clips_and_index(clip)?;
        clips[index].gain_db = if clips[index].gain_keyed() {
            lumit_core::sequence::clip_gain::raised(
                &clips[index].gain_db,
                db - clips[index].gain_level(),
            )
        } else {
            Property::fixed(db)
        };
        self.commit_clips(clips)
    }

    #[frb(sync)]
    pub fn set_clip_gain_keys(&self, clip: Uuid, value: BridgeScalar) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let (mut clips, index) = self.clips_and_index(clip)?;
        let animation = value.animation_at(clip_zero(&layer, &clips[index]))?;
        if let lumit_core::anim::Animation::Static(db) = animation {
            if !db.is_finite() {
                return Err(BridgeError::InvalidTime);
            }
        }
        clips[index].gain_db = Property {
            animation,
            extra: serde_json::Map::new(),
        };
        self.commit_clips(clips)
    }
}
