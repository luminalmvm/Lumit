use super::*;
use lumit_core::sequence::ClipSource;

const INTRINSIC: &str = "clip_transform";

pub(crate) fn is_intrinsic(effect: &EffectInstance) -> bool {
    effect.effect.match_name == "transform"
        && effect
            .extra
            .get(INTRINSIC)
            .and_then(serde_json::Value::as_bool)
            == Some(true)
}

impl LayerReference {
    pub(super) fn default_clip_transform(
        &self,
        clip: Uuid,
    ) -> Result<Option<EffectInstance>, BridgeError> {
        let layer = self.item()?;
        let source = self.clip_in(self.document()?.as_ref(), clip)?.source;
        if layer.audio_only || source == ClipSource::Adjustment {
            return Ok(None);
        }
        let (width, height) = self.clip_picture_size(clip)?;
        Ok(
            lumit_core::fx::builtins::instantiate_for_raster("transform", width, height).map(
                |mut effect| {
                    effect.id = clip;
                    effect.extra.insert(INTRINSIC.to_owned(), true.into());
                    effect
                },
            ),
        )
    }
}
