use std::sync::Arc;

use flutter_rust_bridge::frb;
use lumit_core::store::DocumentStore;

use crate::api::{
    composition::CompositionReference,
    layer::{BridgeLayerInfo, LayerReference},
    project::ProjectReference,
    worker_thread::WorkerRequest,
    BridgeError,
};

impl ProjectReference {
    #[frb(sync)]
    pub fn stage_arm(&self) -> Result<(), BridgeError> {
        self.held_store()?.stage_arm();
        Ok(())
    }

    #[frb(sync)]
    pub fn stage_disarm(&self) -> Result<(), BridgeError> {
        let store = self.held_store()?;
        if store.stage_disarm().is_some() {
            #[cfg(feature = "media")]
            crate::audio::staged::follow(&store);
            self.show_staged();
        }
        Ok(())
    }

    #[frb(sync)]
    pub fn stage_end(&self) -> Result<(), BridgeError> {
        let store = self.held_store()?;
        if let Some(_seq) = store.stage_end() {
            #[cfg(feature = "media")]
            crate::audio::staged::ended(&store.snapshot(), _seq);
            self.show_staged();
        }
        Ok(())
    }

    fn held_store(&self) -> Result<Arc<DocumentStore>, BridgeError> {
        let state = self.state()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        Ok(Arc::clone(&state.store))
    }

    fn show_staged(&self) {
        let Ok(state) = self.state() else {
            return;
        };
        let Ok(state) = state.read() else {
            return;
        };
        if let Some(sender) = &state.sender {
            let _ = sender.send(WorkerRequest::RenderStaged(None));
        }
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn render_staged_at(&self, frame: u64) -> Result<(), BridgeError> {
        self.dispatch(WorkerRequest::RenderStaged(Some(frame)))
    }
}

impl LayerReference {
    #[frb(sync)]
    pub fn staged_info(&self) -> Result<BridgeLayerInfo, BridgeError> {
        let state = ProjectReference::new(self.project_id).state()?;
        let (store, path) = {
            let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
            (Arc::clone(&state.store), state.path.clone())
        };
        self.info_in(&store.stage_view(), path)
    }
}
