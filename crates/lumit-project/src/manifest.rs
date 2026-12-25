use super::{Document, Manifest, ProjectItem, FORMAT, MIN_READER, SCHEMA_VERSION};

impl Manifest {
    pub(super) fn current() -> Self {
        Self {
            format: FORMAT.into(),
            schema_version: SCHEMA_VERSION.into(),
            written_by: format!("lumit {}", env!("CARGO_PKG_VERSION")),
            min_reader: MIN_READER.into(),
            extra: serde_json::Map::new(),
        }
    }

    pub(super) fn for_document(doc: &Document) -> Self {
        let mut manifest = Self::current();
        if doc.items.iter().any(|item| {
            matches!(item, ProjectItem::Composition(comp) if comp.groups.iter().any(|group|
                group.retime.is_some()
                    || group.pass_through && !group.effects.is_empty()
                    || group.members.is_empty()
                    || group.position.is_some_and(|position| position.parent.is_some())
            ))
        }) {
            manifest.min_reader = SCHEMA_VERSION.into();
        }
        manifest
    }
}
