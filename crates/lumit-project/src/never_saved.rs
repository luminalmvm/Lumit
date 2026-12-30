use super::*;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const START: &str = "unsaved.lum";

pub(crate) struct Start {
    document: Document,
    claim: Mutex<Option<OpenClaim>>,
}

impl JournalFile {
    pub fn for_never_saved(document: Document) -> Option<Self> {
        Some(Self::never_saved_in(
            dirs::project_dirs()?.cache_dir(),
            document,
        ))
    }

    #[must_use]
    pub fn never_saved_in(cache: &Path, document: Document) -> Self {
        let mut journal = Self::at_path(journal_in(cache, document.id, None));
        journal.start = Some(Arc::new(Start {
            document,
            claim: Mutex::new(None),
        }));
        journal
    }

    pub fn left_behind() -> Option<Self> {
        Self::left_behind_in(dirs::project_dirs()?.cache_dir())
    }

    #[must_use]
    pub fn left_behind_in(cache: &Path) -> Option<Self> {
        let folders = lumit_ingress::files::list(cache).ok()?;
        let mut found: Vec<_> = folders
            .into_iter()
            .filter_map(|(name, _)| {
                let ops = journal_in(cache, name.parse().ok()?, None);
                let start = ops.with_file_name(START);
                let changed = lumit_ingress::files::modified(&start).ok()?;
                let changed = changed.max(lumit_ingress::files::modified(&ops).unwrap_or(changed));
                Some((changed, start))
            })
            .collect();
        found.sort_by(|a, b| b.cmp(a));
        found.into_iter().find_map(|(_, start)| {
            let claim = OpenClaim::take_in(start.parent()?, &start).ok()?;
            let (document, _) = open(&start).ok()?;
            let journal = Self::never_saved_in(cache, document);
            if journal.start_file().as_deref() != Some(&start) {
                return None;
            }
            journal.start.as_ref()?.hold(claim);
            Some(journal)
        })
    }

    #[must_use]
    pub fn start_file(&self) -> Option<PathBuf> {
        self.start.as_ref()?;
        Some(self.path.with_file_name(START))
    }

    pub fn start_from(&self, copy: &Path) -> Result<(), ProjectError> {
        if let Some(file) = self.start_file() {
            crate::journal_queue::settle(&self.path);
            let bytes = lumit_ingress::files::read(copy)?;
            let _ = lumit_ingress::files::remove_file(&self.path);
            lumit_ingress::files::write_whole(&file, &bytes)?;
        }
        Ok(())
    }

    pub(super) fn write_start(&self) -> Result<(), ProjectError> {
        let (Some(start), Some(file)) = (&self.start, self.start_file()) else {
            return Ok(());
        };
        if lumit_ingress::files::exists(&file) {
            return Ok(());
        }
        let dir = file.parent().unwrap_or(Path::new(""));
        save(&rebase_for_save(&start.document, dir), &file)?;
        start.hold(OpenClaim::take_in(dir, &file).ok().flatten());
        Ok(())
    }

    pub(super) fn forget_start(&self) {
        let Some(file) = self.start_file() else {
            return;
        };
        let lock = file.with_file_name(format!("{}.lock", path_key(&file)));
        let _ = lumit_ingress::files::remove_file(&file);
        let _ = lumit_ingress::files::remove_file(&lock);
        let _ = lumit_ingress::files::remove_dir_all(&file.with_file_name("autosaves"));
    }
}

impl Start {
    fn held(&self) -> MutexGuard<'_, Option<OpenClaim>> {
        self.claim.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hold(&self, claim: Option<OpenClaim>) {
        *self.held() = claim;
    }
}
