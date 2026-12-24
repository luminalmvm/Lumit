use super::*;

impl ProjectReference {
    #[frb(ignore)]
    pub(crate) fn import_while(
        &self,
        paths: Vec<String>,
        bins: Vec<String>,
        ai_import: BridgeAiImport,
        carry_on: &mut dyn FnMut(u64, u64) -> bool,
    ) -> Result<BridgeImported, BridgeError> {
        let total = paths.len() as u64;
        #[cfg(feature = "media")]
        let mut read = Vec::new();
        let mut footage = Vec::new();
        let mut in_runs = std::collections::HashSet::new();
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
            let item = flat.then(|| Self::footage_from_disk(path));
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

        let group = paths.len() > 1 || bins.iter().any(|b| !b.is_empty());
        if group {
            self.begin_undo_group()?;
        }
        let mut made = std::collections::HashMap::new();
        let mut placed = paths.into_iter().zip(footage).enumerate();
        let left_out = placed.try_fold(0_u32, |left_out, (at, (path, item))| {
            #[cfg(feature = "media")]
            if let Some(Some(layered)) = read.get(at) {
                let (missed, folders) = self.place_layers(path.into(), layered)?;
                if let Some(bin) = bins.get(at).filter(|b| !b.is_empty()) {
                    let bin = self.bin_folder(bin, &mut made)?;
                    for folder in folders {
                        self.file_into(folder, bin)?;
                    }
                }
                return Ok(left_out + missed);
            }
            #[cfg(not(feature = "media"))]
            let _ = (at, path);
            let Some(item) = item else {
                return Ok(left_out);
            };
            let item = item?;
            let made_now = item.id;
            let footage = self.file_footage(item)?;
            let bin = bins.get(at).filter(|b| !b.is_empty());
            if let Some(bin) = bin.filter(|_| footage.id == made_now) {
                let folder = self.bin_folder(bin, &mut made)?;
                self.file_into(footage.id, folder)?;
            }
            Ok(left_out)
        });
        if group {
            self.end_undo_group()?;
        }
        Ok(BridgeImported {
            cancelled: false,
            left_out: left_out?,
        })
    }

    #[frb(ignore)]
    fn bin_folder(
        &self,
        bin: &str,
        made: &mut std::collections::HashMap<String, Uuid>,
    ) -> Result<Uuid, BridgeError> {
        let mut parent = None;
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
    fn file_into(&self, item: Uuid, folder: Uuid) -> Result<(), BridgeError> {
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
