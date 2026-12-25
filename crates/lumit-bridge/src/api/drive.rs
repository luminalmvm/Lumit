//! Reading a driven row: what the wire into a parameter carries at a frame.

use flutter_rust_bridge::frb;
use uuid::Uuid;

use crate::api::effect::BridgeExpressionRow;
use crate::api::effect::sampling::driven_value;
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
    let time = layer
        .composition()?
        .frame_rate
        .time_of_frame(frame)
        .map_err(|_| BridgeError::InvalidComp)?;
    let row = BridgeExpressionRow::Effect { effect, param };
    Ok(driven_value(&layer, time.0, Some(&row)))
}
