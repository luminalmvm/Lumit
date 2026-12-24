use super::OpError;
use crate::model::{Layer, LayerKind};
use crate::time::{CompTime, Rational};
use serde_json::Value;

pub fn moved(layer: &mut Layer, by: Rational) -> Result<(), OpError> {
    if by.is_zero() {
        return Ok(());
    }
    let mut next = layer.clone();
    for marker in &mut next.markers {
        let time = marker.time.0.checked_add(by);
        marker.time = CompTime(time.map_err(|_| OpError::InvalidSpan)?);
    }
    let markers = std::mem::take(&mut next.markers);
    let retime = next.retime.take();
    let clips = matches!(next.kind, LayerKind::Sequence { .. })
        .then(|| std::mem::replace(&mut next.kind, LayerKind::Null));
    let mut value = serde_json::to_value(&next).map_err(|_| OpError::InvalidSpan)?;
    if shift(&mut value, by)? {
        next = serde_json::from_value(value).map_err(|_| OpError::InvalidSpan)?;
    }
    next.markers = markers;
    next.retime = retime;
    if let Some(kind) = clips {
        next.kind = kind;
    }
    *layer = next;
    Ok(())
}

fn shift(value: &mut Value, by: Rational) -> Result<bool, OpError> {
    let mut any = false;
    match value {
        Value::Array(list) => {
            for v in list {
                any |= shift(v, by)?;
            }
        }
        Value::Object(fields) => {
            let key = fields.contains_key("interp_in") && fields.contains_key("interp_out");
            let place = if key { "time" } else { "reference_time" };
            if let Some(at) = fields.get_mut(place) {
                let time: Rational =
                    serde_json::from_value(at.clone()).map_err(|_| OpError::InvalidSpan)?;
                let time = time.checked_add(by).map_err(|_| OpError::InvalidSpan)?;
                *at = serde_json::to_value(time).map_err(|_| OpError::InvalidSpan)?;
                any = true;
            }
            for v in fields.values_mut() {
                any |= shift(v, by)?;
            }
        }
        _ => {}
    }
    Ok(any)
}
