use crate::api::{state::lookup, BridgeError};
use lumit_core::edits::layers::stay_put;
use lumit_core::model::Document;
use lumit_core::ops::Op;
use lumit_core::store::DocumentStore;
use std::sync::Arc;
use uuid::Uuid;

pub(crate) fn in_place(store: &DocumentStore, doc: &Arc<Document>, op: Op) -> Op {
    stay_put(doc, op, &|doc, comp, layer| {
        let at = doc.comp(comp).map(|c| store.playhead_time(c));
        let at = at.map_or(0.0, |t| t.0.to_f64());
        lumit_render::build::attach::parent_ops(doc, comp, layer, None, at)
    })
}

pub(crate) fn over(project: Uuid, doc: &Arc<Document>, op: Op) -> Result<Op, BridgeError> {
    let state = lookup::project(project)?;
    let store = {
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        state.store.clone()
    };
    Ok(in_place(&store, doc, op))
}
