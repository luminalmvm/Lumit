//! Reading a driven row: what the wire into a parameter carries at a frame.

use flutter_rust_bridge::frb;
use lumit_core::time::Rational;
use uuid::Uuid;

use crate::api::effect::sampling::{driven_value, driver_shown};
use crate::api::effect::BridgeExpressionRow;
use crate::api::layer::LayerReference;
use crate::api::BridgeError;

/// What the wire into `effect`'s row `param` on `layer` carries at `frame`,
/// or `None` while the row is unwired.
#[frb(sync)]
pub fn driven_value_at(
    layer: LayerReference,
    effect: Uuid,
    param: String,
    frame: i64,
) -> Result<Option<f64>, BridgeError> {
    layer.item()?;
    let row = BridgeExpressionRow::Effect { effect, param };
    Ok(driven_value(&layer, shown_time(&layer, frame)?, Some(&row)))
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeDriverLevel {
    pub driver: Uuid,
    pub fill: f64,
    pub colour: Option<[f32; 4]>,
}

pub fn driver_levels(
    layer: LayerReference,
    frame: i64,
) -> Result<Vec<BridgeDriverLevel>, BridgeError> {
    use lumit_core::fx::drivers::level::Shown;
    let time = shown_time(&layer, frame)?;
    Ok(driver_shown(&layer, time)?
        .into_iter()
        .map(|l| {
            let (fill, colour) = match l.shown {
                Shown::Fill(at) => (f64::from(at), None),
                Shown::Colour(c) => (1.0, Some(c)),
            };
            BridgeDriverLevel {
                driver: l.driver,
                fill,
                colour,
            }
        })
        .collect())
}

fn shown_time(layer: &LayerReference, frame: i64) -> Result<Rational, BridgeError> {
    let comp = layer.composition()?;
    comp.frame_rate
        .time_of_frame(lumit_core::group::retime::shown_frame(
            &comp,
            layer.layer_id,
            frame,
        ))
        .map(|t| t.0)
        .map_err(|_| BridgeError::InvalidComp)
}
