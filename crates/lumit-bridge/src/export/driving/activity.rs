use super::{Item, Run};
use crate::api::export::session::BridgeExportActivity;

pub(super) fn read(run: &Run, item: &Item) -> Option<BridgeExportActivity> {
    if run.current != Some(item.id) {
        return None;
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use crate::api::export::session::BridgeExportPhase as Stage;
        use lumit_render::export::resume::Phase;
        let progress = run.handle.as_ref()?.activity();
        if !super::super::export_format(&item.spec.codec).is_ok_and(|f| f.resumable()) {
            return None;
        }
        Some(BridgeExportActivity {
            phase: match progress.phase {
                Phase::Preparing => Stage::Preparing,
                Phase::Checking => Stage::Checking,
                Phase::Mixing => Stage::Mixing,
                Phase::Reusing => Stage::Reusing,
                Phase::Exporting => Stage::Exporting,
                Phase::Finalising => Stage::Finalising,
            },
            first: progress.first as u64,
            end: progress.end as u64,
            rate: progress.rate,
            previous: progress.previous as u64,
            kept: progress.kept as u64,
            revision: progress.revision,
            mixing: progress.mixing,
            can_revise: item.group.is_none() && item.version.is_empty(),
        })
    }
}
