use lumit_core::model::{Composition, Document, ProjectItem};
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::Arc;
use uuid::Uuid;

pub(crate) struct CompView {
    _doc: Arc<Document>,
    comp: NonNull<Composition>,
}

impl CompView {
    pub(crate) fn of(doc: Arc<Document>, id: Uuid) -> Option<Self> {
        let comp = match doc.item(id)? {
            ProjectItem::Composition(comp) => NonNull::from(comp),
            _ => return None,
        };
        Some(Self { _doc: doc, comp })
    }
}

impl Deref for CompView {
    type Target = Composition;

    fn deref(&self) -> &Composition {
        // SAFETY: `comp` points into the document `_doc` keeps alive, and a document behind an `Arc` is never written to.
        unsafe { self.comp.as_ref() }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::CompView;
    use lumit_core::model::{Document, ProjectItem};
    use std::sync::Arc;

    #[test]
    fn a_view_reads_its_own_document_after_the_next_one_drops() {
        let doc =
            lumit_project::fixtures::stress_document(&lumit_project::fixtures::StressParams::TINY);
        let id = doc
            .items
            .iter()
            .find_map(|item| match item {
                ProjectItem::Composition(comp) => Some(comp.id),
                _ => None,
            })
            .unwrap();
        let doc = Arc::new(doc);
        let view = CompView::of(Arc::clone(&doc), id).unwrap();
        let was = view.name.clone();
        let mut next = Document::clone(&doc);
        if let Some(ProjectItem::Composition(comp)) = next.item_mut(id) {
            comp.name = format!("{was} renamed");
        }
        drop(doc);
        drop(next);
        assert_eq!(view.name, was);
        assert!(CompView::of(Arc::new(Document::new()), id).is_none());
    }
}
