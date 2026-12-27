use super::{document_for, BridgeExpressionRow, BridgeRational, BridgeScalar, LayerReference};
use crate::api::BridgeError;
use lumit_core::anim::Animation;
use lumit_core::expression::{self, ExpressionContext};
use lumit_core::time::{layer_time, Rational};
use uuid::Uuid;

pub fn sample_graph_curve(
    scalar: BridgeScalar,
    layer: LayerReference,
    start: BridgeRational,
    end: BridgeRational,
    intervals: u32,
    row: Option<BridgeExpressionRow>,
    placement: Option<(LayerReference, Uuid)>,
) -> Result<Vec<f64>, BridgeError> {
    let time =
        |t: BridgeRational| Rational::new(t.num, t.den).map_err(|_| BridgeError::InvalidTime);
    let start = time(start)?;
    let end = time(end)?;
    if end <= start || !(1..8192).contains(&intervals) {
        return Err(BridgeError::InvalidTime);
    }
    let doc = document_for(&layer).ok_or(BridgeError::InvalidComp)?;
    let view = if let Some((owner, id)) = placement {
        if owner.project_id != layer.project_id {
            return Err(BridgeError::InvalidComp);
        }
        let host = doc.comp(owner.comp_id).ok_or(BridgeError::InvalidComp)?;
        let lane = host
            .layers
            .iter()
            .find(|item| item.id == owner.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        let clip = crate::editorial_placement::find(lane, id)?;
        if clip.artwork_source() != Some(layer.comp_id) {
            return Err(BridgeError::InvalidComp);
        }
        let source = doc.comp(layer.comp_id).ok_or(BridgeError::InvalidComp)?;
        Some((lane.start_offset.0, clip, source))
    } else {
        None
    };
    let step = end
        .checked_sub(start)
        .map_err(|_| BridgeError::InvalidTime)?
        .to_f64()
        / f64::from(intervals);
    let times = (0..=intervals).map(|i| {
        let t = start.to_f64() + step * f64::from(i);
        if let Some((base, clip, source)) = &view {
            let local =
                layer_time(t, *base).clamp(clip.place_start.to_f64(), clip.place_end().to_f64());
            clip.nested_time(source, local)
        } else {
            t
        }
    });
    expression::within_steps(expression::INTERFACE_STEPS.saturating_mul(20), || {
        if let BridgeScalar::Expression(expr, language, _) = scalar {
            let context = ExpressionContext {
                document: doc.clone(),
                comp: Some(layer.comp_id),
                layer: Some(layer.layer_id),
                comp_time: 0.0,
                current_depth: 0,
                inputs: None,
            };
            return Ok(expression::evaluate_range(
                language.read(),
                &expr,
                Some(&context),
                times,
                row.as_ref().map(BridgeExpressionRow::core),
            ));
        }
        match scalar.animation_at(Rational::ZERO)? {
            Animation::Keyframed(keys) => times
                .map(|t| lumit_core::anim::evaluate(&keys, t).ok_or(BridgeError::InvalidKeyframes))
                .collect(),
            Animation::Static(value) => Ok(vec![value; intervals as usize + 1]),
            _ => Err(BridgeError::InvalidKeyframes),
        }
    })
}
