use super::{LumitBridgeState, PROJECTS};
use crate::api::BridgeError;
use flutter_rust_bridge::frb;
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak};
use uuid::Uuid;

pub(crate) type State = RwLock<LumitBridgeState>;
type Stages = BTreeMap<Uuid, (Weak<State>, bool)>;
static STAGES: LazyLock<Mutex<Stages>> = LazyLock::new(Mutex::default);

#[frb(ignore)]
pub(crate) fn project(id: Uuid) -> Result<Arc<State>, BridgeError> {
    let open = PROJECTS
        .read()
        .map_err(|_| BridgeError::ReadFailed)?
        .get(&id)
        .cloned();
    if let Some(state) = open {
        return Ok(state);
    }
    STAGES
        .lock()
        .map_err(|_| BridgeError::ReadFailed)?
        .get(&id)
        .and_then(|(state, _)| state.upgrade())
        .ok_or(BridgeError::InvalidProject)
}

pub(crate) fn attach(id: Uuid, state: &Arc<State>, sample: bool) -> Result<(), BridgeError> {
    STAGES
        .lock()
        .map_err(|_| BridgeError::WriteFailed)?
        .insert(id, (Arc::downgrade(state), sample));
    Ok(())
}

pub(crate) fn detach(id: Uuid) {
    if let Ok(mut stages) = STAGES.lock() {
        stages.remove(&id);
    }
}

pub(crate) fn sample(id: Uuid) -> bool {
    STAGES
        .lock()
        .is_ok_and(|stages| stages.get(&id).is_some_and(|(_, sample)| *sample))
}
