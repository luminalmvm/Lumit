use flutter_rust_bridge::frb;
use uuid::Uuid;

use crate::api::{effect::BridgeRational, layer::LayerReference, BridgeError};

impl LayerReference {
    #[frb(sync)]
    pub fn toggle_shape_path_key(&self, id: Uuid, time: BridgeRational) -> Result<(), BridgeError> {
        self.edit_shape_item(id, time, |item, time| {
            if let Some(i) = item.path_keys.iter().position(|k| k.time == time) {
                let gone = item.path_keys.remove(i);
                if item.path_keys.is_empty() {
                    item.path = gone.path;
                }
            } else {
                let path = item.path_at(time.to_f64()).into_owned();
                let at = item
                    .path_keys
                    .iter()
                    .position(|k| k.time > time)
                    .unwrap_or(item.path_keys.len());
                item.path_keys.insert(
                    at,
                    lumit_core::mask::PathKeyframe {
                        time,
                        path,
                        interp_in: crate::api::new_keys::side(),
                        interp_out: crate::api::new_keys::side(),
                    },
                );
            }
        })
    }

    #[frb(sync)]
    pub fn clear_shape_path_keys(&self, id: Uuid, time: BridgeRational) -> Result<(), BridgeError> {
        self.edit_shape_item(id, time, |item, time| {
            item.path = item.path_at(time.to_f64()).into_owned();
            item.path_keys.clear();
        })
    }

    #[frb(sync)]
    pub fn set_shape_path_expression(
        &self,
        id: Uuid,
        expression: Option<String>,
        time: BridgeRational,
    ) -> Result<(), BridgeError> {
        self.edit_shape_item(id, time, |item, _| {
            item.path_expression = expression.filter(|e| !e.trim().is_empty());
        })
    }
}
