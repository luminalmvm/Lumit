use super::*;

impl Row {
    pub(super) fn of(layer: &Layer) -> Cut<Option<Row>> {
        let LayerKind::Sequence { clips } = &layer.kind else {
            return Ok(None);
        };
        let offset = layer.start_offset.0;
        let mut clips = clips.clone();
        if !offset.is_zero() {
            for c in &mut clips {
                c.place_start = c.place_start.checked_add(offset)?;
            }
        }
        Ok(Some(Row {
            id: layer.id,
            audio_only: layer.audio_only,
            locked: layer.switches.locked,
            exclude_from_ripple: layer.switches.exclude_from_ripple,
            audible: layer.switches.audible,
            offset,
            clips,
            fresh: None,
            at: 0,
        }))
    }
}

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
