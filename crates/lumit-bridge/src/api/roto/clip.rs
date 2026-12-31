use flutter_rust_bridge::frb;
use lumit_core::group::retime::{moment_shown, GroupClocks};
use lumit_core::model::{EffectInstance, Layer, LayerKind};
use lumit_core::roto::{RotoBlock, ROTO_BRUSH};
use lumit_core::sequence::{Clip, ClipSource};
use uuid::Uuid;

use crate::api::layer::{InstanceHome, LayerReference};
use crate::api::BridgeError;

use super::{BridgeRotoStatus, BridgeRotoStrokeKind, Source};

fn placement(layer: &Layer, id: Uuid) -> Result<&Clip, BridgeError> {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return Err(BridgeError::NotFootage);
    };
    clips
        .iter()
        .find(|clip| clip.id == id)
        .ok_or(BridgeError::InvalidLayer)
}

fn source(layer: &LayerReference, clip: &Clip) -> Result<Source, BridgeError> {
    match clip.source {
        ClipSource::Footage(item) => Ok((layer.project_id(), item)),
        _ => Err(BridgeError::NotFootage),
    }
}

fn brush(clip: &Clip, id: Uuid) -> Result<&EffectInstance, BridgeError> {
    clip.effects
        .iter()
        .find(|fx| fx.id == id && fx.effect.match_name == ROTO_BRUSH)
        .ok_or(BridgeError::InvalidEffect)
}

impl LayerReference {
    #[frb(sync)]
    pub fn clip_roto_first_stroke(
        &self,
        clip: Uuid,
        points: Vec<f32>,
        radius: f32,
        kind: BridgeRotoStrokeKind,
        frame: i64,
    ) -> Result<Uuid, BridgeError> {
        source(self, placement(&self.item()?, clip)?)?;
        let stroke = super::stroke_of(&points, radius, kind, frame)?;
        let (width, height) = self.clip_picture_size(clip)?;
        let mut instance =
            lumit_core::fx::builtins::instantiate_for_raster(ROTO_BRUSH, width, height)
                .ok_or(BridgeError::UnknownEffectName)?;
        lumit_core::fx::builtins::point_self_layer_params_at(&mut instance, self.id());
        instance.roto = Some(RotoBlock {
            base_frame: Some(frame),
            strokes: vec![stroke],
            prompts: Vec::new(),
        });
        let id = instance.id;
        self.with_instances(InstanceHome::Clip(clip), move |effects| {
            effects.insert(0, instance);
            Ok(())
        })?;
        Ok(id)
    }

    #[frb(sync)]
    pub fn clip_roto_source_frame(&self, clip: Uuid, frame: i64) -> Result<i64, BridgeError> {
        let item = self.item()?;
        let clip = placement(&item, clip)?;
        let comp = self.composition()?;
        let time = moment_shown(&comp, &GroupClocks::new(&comp), item.id, frame)
            .ok_or(BridgeError::InvalidTime)?;
        let at = time
            .0
            .checked_sub(item.start_offset.0)
            .map_err(|_| BridgeError::InvalidTime)?;
        if at < clip.place_start || at >= clip.place_end() {
            return Err(BridgeError::InvalidTime);
        }
        super::source_frame_at(source(self, clip)?, clip.held_source_time(at.to_f64()))
    }

    #[frb(sync)]
    pub fn clip_roto_status(
        &self,
        clip: Uuid,
        effect: Uuid,
    ) -> Result<BridgeRotoStatus, BridgeError> {
        let item = self.item()?;
        super::status_of(brush(placement(&item, clip)?, effect)?)
    }

    #[frb(sync)]
    pub fn clip_roto_solve_frame(
        &self,
        clip: Uuid,
        effect: Uuid,
        frame: i64,
    ) -> Result<bool, BridgeError> {
        let item = self.item()?;
        let clip = placement(&item, clip)?;
        super::solve_frame(source(self, clip)?, brush(clip, effect)?, frame)
    }
}

pub(in crate::api) fn try_press(
    layer: &LayerReference,
    effect: Uuid,
    param: &str,
) -> Option<Result<(), BridgeError>> {
    let item = layer.item().ok()?;
    let LayerKind::Sequence { clips } = &item.kind else {
        return None;
    };
    let (clip, fx) = clips
        .iter()
        .find_map(|clip| brush(clip, effect).ok().map(|fx| (clip, fx)))?;
    let source = source(layer, clip);
    let range = super::analysis_range(
        &source,
        Some((clip.source_in.to_f64(), clip.source_out.to_f64())),
    );
    Some(super::press(source, fx, param, range))
}
