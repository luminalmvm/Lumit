use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct Listing {
    #[cfg(feature = "media")]
    folder: lumit_media::sequence::Folder,
}

impl Listing {
    #[cfg(feature = "media")]
    pub(crate) fn run(&mut self, picked: &Path) -> Option<(PathBuf, String)> {
        lumit_media::sequence::is_still(picked)
            .then(|| self.folder.detect(picked))
            .flatten()
            .filter(|run| run.count > 1)
            .map(|run| (run.first.clone(), run.display_name()))
    }

    #[cfg(not(feature = "media"))]
    pub(crate) fn run(&mut self, _picked: &Path) -> Option<(PathBuf, String)> {
        None
    }
}
