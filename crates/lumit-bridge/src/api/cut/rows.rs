use super::*;

impl<'a> Edit<'a> {
    pub(super) fn open(of: &'a CompositionReference) -> Cut<Self> {
        let (base, revision) = of
            .project()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot_and_revision();
        Self::over(of, base, revision)
    }

    pub(super) fn over(
        of: &'a CompositionReference,
        base: std::sync::Arc<lumit_core::model::Document>,
        revision: u64,
    ) -> Cut<Self> {
        let comp = base.comp(of.id()).ok_or(BridgeError::InvalidComp)?.clone();
        let mut edit = Self::from_comp(of, comp)?;
        edit.base = Some(base);
        edit.revision = revision;
        Ok(edit)
    }

    pub(super) fn from_comp(of: &'a CompositionReference, mut comp: Composition) -> Cut<Self> {
        let mut rows = Vec::new();
        for layer in &mut comp.layers {
            if let Some(projected) = crate::editorial_placement::layer(layer)? {
                *layer = projected;
            }
            rows.extend(Row::of(layer)?);
        }
        Ok(Edit {
            of,
            base: None,
            revision: 0,
            divisions: Default::default(),
            comp,
            rows,
            carried: Vec::new(),
            first: Vec::new(),
            gone: Vec::new(),
            arriving: None,
        })
    }
}
