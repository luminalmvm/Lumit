use super::*;

impl ProjectReference {
    /// [`Self::import_files`], which stops when `carry_on` says no. It is
    /// asked before each file is read, with how many have been and how many
    /// there are, and once more before the project is touched.
    ///
    /// Everything that reads the disk happens in that first pass, so the bar
    /// moves and Cancel works however slow the drive is. Filing what was read
    /// afterwards is quick.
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

        let group = parent.is_some() || paths.len() > 1 || bins.iter().any(|b| !b.is_empty());
        if group {
            self.begin_undo_group()?;
        }
        let mut made = std::collections::HashMap::new();
        let mut placed = paths.into_iter().zip(footage).enumerate();
        let left_out = placed.try_fold(0_u32, |left_out, (at, (path, item))| {
            #[cfg(feature = "media")]
            if let Some(Some(layered)) = read.get(at) {
                let (missed, folders) = self.place_layers(path.into(), layered)?;
                let into=match bins.get(at).filter(|b|!b.is_empty()){
                    Some(bin)=>Some(self.bin_folder(parent,bin,&mut made)?),None=>parent,
                };
                if let Some(bin)=into {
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
            if footage.id==made_now {
                let into=match bins.get(at).filter(|b|!b.is_empty()){
                    Some(bin)=>Some(self.bin_folder(parent,bin,&mut made)?),None=>parent,
                };
                if let Some(folder)=into {self.file_into(footage.id,folder)?;}
            }
            Ok(left_out)
        });
        // A group left open records nothing, so it closes whatever happened.
        if group {
            self.end_undo_group()?;
        }
        Ok(BridgeImported {
            cancelled: false,
            left_out: left_out?,
        })
    }
}
