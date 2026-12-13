use lumit_budget::{Ledger, Reservation, Tier};
use lumit_core::model::{Composition, Document, LayerKind};
use lumit_core::sequence::{picture_index::PictureIndex, Clip, Shown};
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::size_of;
use std::sync::{Arc, Weak};

const MIN_INDEXED_CLIPS: usize = 16;

#[derive(Default)]
pub(crate) struct SequencePlans {
    state: RefCell<Snapshot>,
}

#[derive(Default)]
struct Snapshot {
    document: Weak<Document>,
    compositions: HashMap<usize, Visit>,
}

enum Visit {
    Seen,
    Indexed(Option<Arc<SequenceIndices>>),
}

pub(crate) struct SequenceIndices {
    layers: Vec<(usize, PictureIndex)>,
    _memory: Reservation,
}

#[derive(Clone, Copy)]
pub(crate) struct SequencePlan<'a> {
    doc: &'a Arc<Document>,
    ledger: &'a Arc<Ledger>,
    state: &'a RefCell<Snapshot>,
}

impl SequencePlans {
    pub(crate) fn for_document<'a>(
        &'a self,
        doc: &'a Arc<Document>,
        ledger: &'a Arc<Ledger>,
    ) -> Option<SequencePlan<'a>> {
        let mut state = self.state.borrow_mut();
        if state.document.as_ptr() != Arc::as_ptr(doc) {
            state.compositions.clear();
            state.document = Arc::downgrade(doc);
        }
        if ledger.pressure(Tier::Ram).should_trim() {
            state.compositions.clear();
            return None;
        }
        Some(SequencePlan {
            doc,
            ledger,
            state: &self.state,
        })
    }
}

impl SequenceIndices {
    fn build(comp: &Composition, ledger: &Arc<Ledger>) -> Option<Self> {
        let rows = || {
            comp.layers
                .iter()
                .enumerate()
                .filter_map(|(layer, entry)| match &entry.kind {
                    LayerKind::Sequence { clips }
                        if !entry.audio_only && clips.len() >= MIN_INDEXED_CLIPS =>
                    {
                        Some((layer, clips.as_slice()))
                    }
                    _ => None,
                })
        };
        let (count, bytes) = rows().fold((0, 0u64), |(count, bytes), (_, clips)| {
            (
                count + 1,
                bytes.saturating_add(PictureIndex::bytes(clips.len())),
            )
        });
        if count == 0 || crate::cancel::requested() {
            return None;
        }
        let weight = bytes.saturating_add((count * size_of::<(usize, PictureIndex)>()) as u64);
        let memory = ledger.try_reserve(Tier::Ram, weight)?;
        let mut layers = Vec::with_capacity(count);
        for (layer, clips) in rows() {
            layers.push((layer, PictureIndex::new(clips, crate::cancel::requested)?));
        }
        Some(Self {
            layers,
            _memory: memory,
        })
    }

    pub(crate) fn index(&self, layer: usize) -> Option<&PictureIndex> {
        let index = self
            .layers
            .binary_search_by_key(&layer, |&(order, _)| order)
            .ok()?;
        Some(&self.layers[index].1)
    }
}

impl SequencePlan<'_> {
    pub(crate) fn for_comp(self, comp: &Composition) -> Option<Arc<SequenceIndices>> {
        let address = std::ptr::from_ref(comp).addr();
        {
            let mut state = self.state.borrow_mut();
            if state.document.as_ptr() != Arc::as_ptr(self.doc) {
                return None;
            }
            match state.compositions.get(&address) {
                Some(Visit::Indexed(indices)) => return indices.clone(),
                Some(Visit::Seen) => {}
                None => {
                    if self
                        .doc
                        .comp(comp.id)
                        .is_some_and(|own| std::ptr::eq(own, comp))
                    {
                        state.compositions.insert(address, Visit::Seen);
                    }
                    return None;
                }
            }
        }
        let indices = SequenceIndices::build(comp, self.ledger).map(Arc::new);
        if !crate::cancel::requested() {
            self.state
                .borrow_mut()
                .compositions
                .insert(address, Visit::Indexed(indices.clone()));
        }
        indices
    }
}

pub(crate) fn shown<'a>(
    index: Option<&PictureIndex>,
    clips: &'a [Clip],
    layer_time: f64,
) -> Shown<'a> {
    match index {
        Some(index) => index.shown_at(clips, layer_time),
        None => lumit_core::sequence::shown_at(clips, layer_time),
    }
}
