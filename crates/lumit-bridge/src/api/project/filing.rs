use flutter_rust_bridge::frb;
use lumit_core::ops::Op;
use uuid::Uuid;

use super::{BridgeError, ProjectReference};

impl ProjectReference {
    #[frb(ignore)]
    pub(super) fn bin_folder(
        &self,
        mut parent: Option<Uuid>,
        bin: &str,
        made: &mut std::collections::HashMap<String, Uuid>,
    ) -> Result<Uuid, BridgeError> {
        let mut key = String::new();
        for name in bin.split('/') {
            key.push_str(name);
            key.push('/');
            let id = match made.get(&key) {
                Some(id) => *id,
                None => {
                    let id = self.new_folder(name.into(), parent)?.id;
                    made.insert(key.clone(), id);
                    id
                }
            };
            parent = Some(id);
        }
        parent.ok_or(BridgeError::InvalidItem)
    }

    #[frb(ignore)]
    pub(super) fn file_into(&self, item: Uuid, folder: Uuid) -> Result<(), BridgeError> {
        let state = self.state()?;
        let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        let ops = lumit_core::ops::move_to_folder_ops(&state.store.snapshot(), item, folder)
            .ok_or(BridgeError::InvalidItem)?;
        if ops.is_empty() {
            return Ok(());
        }
        state
            .store
            .commit(Op::Batch { ops })
            .map(|_| ())
            .map_err(BridgeError::OpError)
    }
}
