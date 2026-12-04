use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use flutter_rust_bridge::frb;
use uuid::Uuid;

use crate::api::composition::{BridgeCompModel, CompositionReference};
use crate::api::layer::BridgeLayerInfo;
use crate::api::BridgeError;

#[frb(non_opaque)]
pub struct BridgeModelPatch {
    pub model: BridgeCompModel,
    pub order: Vec<Uuid>,
    pub token: u64,
}

struct Held {
    project: Uuid,
    comp: Uuid,
    token: u64,
    layers: HashMap<Uuid, BridgeLayerInfo>,
}

static HELD: Mutex<Option<Held>> = Mutex::new(None);
static TOKENS: AtomicU64 = AtomicU64::new(0);

impl CompositionReference {
    #[frb(sync)]
    pub fn get_model_patch(&self, held: u64) -> Result<BridgeModelPatch, BridgeError> {
        let mut model = self.get_model()?;
        let mut slot = HELD.lock().map_err(|_| BridgeError::ReadFailed)?;
        let was = slot
            .take()
            .filter(|h| h.token == held && h.project == self.project && h.comp == self.id)
            .map(|h| h.layers)
            .unwrap_or_default();
        let mut layers = HashMap::with_capacity(model.layers.len());
        let mut order = Vec::with_capacity(model.layers.len());
        let mut changed = Vec::new();
        for entry in std::mem::take(&mut model.layers) {
            let id = entry.layer.id();
            order.push(id);
            if was.get(&id) == Some(&entry.info) {
                layers.insert(id, entry.info);
            } else {
                layers.insert(id, entry.info.clone());
                changed.push(entry);
            }
        }
        model.layers = changed;
        let token = TOKENS.fetch_add(1, Ordering::Relaxed) + 1;
        *slot = Some(Held {
            project: self.project,
            comp: self.id,
            token,
            layers,
        });
        Ok(BridgeModelPatch {
            model,
            order,
            token,
        })
    }
}
