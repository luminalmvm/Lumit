use super::*;
use crate::gathered::Gathered;

impl ProjectReference {
    #[frb(ignore)]
    pub(crate) fn import_while(
        &self,
        paths: Vec<String>,
        bins: Vec<String>,
        parent: Option<Uuid>,
        ai_import: BridgeAiImport,
        carry_on: &mut dyn FnMut(u64, u64) -> bool,
    ) -> Result<BridgeImported, BridgeError> {
        let total = paths.len() as u64;
        #[cfg(feature = "media")]
        let mut read = Vec::new();
        let mut footage = Vec::new();
        let mut in_runs = std::collections::HashSet::new();
        let mut listing = crate::listing::Listing::default();
        let mut stopped = false;
        for (at, path) in paths.iter().enumerate() {
            stopped = !carry_on(at as u64, total);
            if stopped {
                break;
            }
            if in_runs.contains(std::path::Path::new(path)) {
                footage.push(None);
                #[cfg(feature = "media")]
                read.push(None);
                continue;
            }
            #[cfg(feature = "media")]
            let layered = crate::layered::Layered::open(std::path::Path::new(path), ai_import);
            #[cfg(not(feature = "media"))]
            let _ = ai_import;
            #[cfg(feature = "media")]
            let flat = layered.is_none();
            #[cfg(not(feature = "media"))]
            let flat = true;
            let item = flat.then(|| Self::footage_listed(path, &mut listing));
            if let Some(Ok(first)) = &item {
                if first.sequence.is_some() {
                    let first = (&first.media.absolute_path).into();
                    in_runs.extend(crate::packing::run_files(first, true));
                }
            }
            footage.push(item);
            #[cfg(feature = "media")]
            read.push(layered);
        }
        if stopped || !carry_on(total, total) {
            return Ok(BridgeImported {
                cancelled: true,
                left_out: 0,
            });
        }

        let left_out = self.place(parent, |gathered| {
            for (at, (path, item)) in paths.iter().zip(footage).enumerate() {
                let bin = bins.get(at).filter(|b| !b.is_empty()).map(String::as_str);
                #[cfg(feature = "media")]
                if let Some(Some(layered)) = read.get(at) {
                    gathered.layered(std::path::Path::new(path), layered, bin)?;
                    continue;
                }
                #[cfg(not(feature = "media"))]
                let _ = path;
                if let Some(item) = item {
                    gathered.footage(item?, bin)?;
                }
            }
            Ok(())
        })?;
        Ok(BridgeImported {
            cancelled: false,
            left_out,
        })
    }

    #[frb(ignore)]
    pub(super) fn place(
        &self,
        parent: Option<Uuid>,
        gather: impl FnOnce(&mut Gathered) -> Result<(), BridgeError>,
    ) -> Result<u32, BridgeError> {
        let state = self.state()?;
        let doc = {
            let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
            state.store.snapshot()
        };
        let mut gathered = Gathered::new(lumit_core::model::Document::clone(&doc));
        gathered.in_folder(parent)?;
        let done = gather(&mut gathered);
        let edits = gathered.finish()?;
        let group = edits.len() > 1;
        if group {
            self.begin_undo_group()?;
        }
        let kept = edits.into_iter().try_for_each(|(edit, was)| {
            let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
            let landed = state.store.commit_over(edit, &was);
            landed.map(|_| ()).map_err(BridgeError::OpError)
        });
        if group {
            self.end_undo_group()?;
        }
        let left_out = gathered.left_out;
        gathered.read_ahead();
        done.and(kept).map(|()| left_out)
    }
}
