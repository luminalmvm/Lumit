use lumit_budget::{Ledger, Reservation, Tier};
use lumit_core::model::{Composition, Document, LayerKind};
use lumit_core::sequence::list::Revision;
use lumit_core::sequence::{picture_index::PictureIndex, Clip, Shown};
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::size_of;
use std::sync::{Arc, Weak};
use uuid::Uuid;

const MIN_INDEXED_CLIPS: usize = 16;

#[derive(Default)]
pub(crate) struct SequencePlans {
    state: RefCell<Snapshot>,
}

#[derive(Default)]
struct Snapshot {
    document: Weak<Document>,
    compositions: HashMap<usize, Option<Arc<SequenceIndices>>>,
    previous: HashMap<Uuid, Arc<SequenceIndices>>,
}

pub(crate) struct SequenceIndices {
    id: Uuid,
    layers: Vec<Indexed>,
}

struct Indexed {
    order: usize,
    owner: Uuid,
    revision: Revision,
    spans: Arc<Spans>,
}

struct Spans {
    index: PictureIndex,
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
        if ledger.pressure(Tier::Ram).should_trim() {
            state.compositions.clear();
            state.previous.clear();
            return None;
        }
        if state.document.as_ptr() != Arc::as_ptr(doc) {
            state.previous = std::mem::take(&mut state.compositions)
                .into_values()
                .flatten()
                .map(|indices| (indices.id, indices))
                .collect();
            state.document = Arc::downgrade(doc);
        }
        Some(SequencePlan {
            doc,
            ledger,
            state: &self.state,
        })
    }
}

impl SequenceIndices {
    fn build(
        comp: &Composition,
        ledger: &Arc<Ledger>,
        prior: Option<Arc<Self>>,
    ) -> Option<Arc<Self>> {
        let rows = comp
            .layers
            .iter()
            .enumerate()
            .filter_map(|(order, layer)| match &layer.kind {
                LayerKind::Sequence { clips }
                    if !layer.audio_only && clips.len() >= MIN_INDEXED_CLIPS =>
                {
                    Some((order, layer.id, clips))
                }
                _ => None,
            });
        if let Some(old) = &prior {
            let mut rows = rows.clone();
            if old.layers.iter().all(|row| {
                rows.next().is_some_and(|(at, id, clips)| {
                    row.order == at && row.owner == id && clips.unchanged(&row.revision)
                })
            }) && rows.next().is_none()
            {
                return prior;
            }
        }
        let mut layers = Vec::new();
        for (order, owner, clips) in rows {
            if crate::cancel::requested() {
                return None;
            }
            let kept = prior.as_ref().and_then(|old| old.row(order)).filter(|row| {
                row.owner == owner
                    && (clips.unchanged(&row.revision) || row.spans.index.covers(clips))
            });
            let spans = match kept {
                Some(row) => Arc::clone(&row.spans),
                None => {
                    let bytes = PictureIndex::bytes(clips.len())
                        .saturating_add(size_of::<Indexed>() as u64);
                    let Some(memory) = ledger.try_reserve(Tier::Ram, bytes) else {
                        continue;
                    };
                    let Some(index) = PictureIndex::new(clips, crate::cancel::requested) else {
                        continue;
                    };
                    Arc::new(Spans {
                        index,
                        _memory: memory,
                    })
                }
            };
            layers.push(Indexed {
                order,
                owner,
                revision: clips.revision(),
                spans,
            });
        }
        (!layers.is_empty()).then(|| {
            Arc::new(Self {
                id: comp.id,
                layers,
            })
        })
    }

    fn row(&self, layer: usize) -> Option<&Indexed> {
        let index = self
            .layers
            .binary_search_by_key(&layer, |row| row.order)
            .ok()?;
        self.layers.get(index)
    }

    pub(crate) fn index(&self, layer: usize) -> Option<&PictureIndex> {
        Some(&self.row(layer)?.spans.index)
    }
}

impl SequencePlan<'_> {
    pub(crate) fn for_comp(self, comp: &Composition) -> Option<Arc<SequenceIndices>> {
        let address = std::ptr::from_ref(comp).addr();
        let prior = {
            let mut state = self.state.borrow_mut();
            if state.document.as_ptr() != Arc::as_ptr(self.doc) {
                return None;
            }
            if let Some(known) = state.compositions.get(&address) {
                return known.clone();
            }
            if !self
                .doc
                .comp(comp.id)
                .is_some_and(|stored| std::ptr::eq(stored, comp))
            {
                return None;
            }
            state.previous.remove(&comp.id)
        };
        let indices = SequenceIndices::build(comp, self.ledger, prior);
        if !crate::cancel::requested() {
            self.state
                .borrow_mut()
                .compositions
                .insert(address, indices.clone());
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
