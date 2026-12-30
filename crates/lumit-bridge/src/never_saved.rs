use lumit_core::model::Document;
use lumit_project::JournalFile;
use std::sync::{Mutex, PoisonError};

static OFFERED: Mutex<Option<JournalFile>> = Mutex::new(None);

pub(crate) fn keep(left: JournalFile) {
    *OFFERED.lock().unwrap_or_else(PoisonError::into_inner) = Some(left);
}

pub(crate) fn take() -> Option<JournalFile> {
    OFFERED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
}

#[cfg(not(test))]
pub(crate) fn journal(document: &Document) -> Option<JournalFile> {
    JournalFile::for_never_saved(document.clone())
}

#[cfg(not(test))]
pub(crate) fn left_behind() -> Option<JournalFile> {
    JournalFile::left_behind()
}

#[cfg(test)]
fn journals() -> Option<std::path::PathBuf> {
    crate::api::state::TEST_JOURNAL_DIR.with(|dir| dir.borrow().clone())
}

#[cfg(test)]
pub(crate) fn journal(document: &Document) -> Option<JournalFile> {
    Some(JournalFile::never_saved_in(&journals()?, document.clone()))
}

#[cfg(test)]
pub(crate) fn left_behind() -> Option<JournalFile> {
    JournalFile::left_behind_in(&journals()?)
}
