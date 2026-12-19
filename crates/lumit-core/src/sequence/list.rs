use super::picture_index::PictureIndex;
use super::Clip;
use crate::time::Rational;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock, Weak};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Clips(Arc<Row>);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
struct Row {
    items: Vec<Clip>,
    #[serde(skip)]
    order: OnceLock<PictureIndex>,
    #[serde(skip)]
    listeners: OnceLock<Arc<[usize]>>,
    #[serde(skip)]
    span: OnceLock<Option<(Rational, Rational)>>,
}

#[derive(Clone, Default)]
pub struct Revision(Weak<Row>);

impl Clips {
    pub fn span(&self) -> Option<(Rational, Rational)> {
        *self.0.span.get_or_init(|| super::clips_span(self))
    }

    pub(super) fn index(&self) -> &PictureIndex {
        self.0
            .order
            .get_or_init(|| PictureIndex::new(&self.0.items))
    }

    pub(super) fn listeners(&self) -> Arc<[usize]> {
        self.0
            .listeners
            .get_or_init(|| {
                self.0
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(|(i, clip)| {
                        let listens = clip.stored_effects().any(|fx| {
                            fx.params.iter().any(|param| {
                                matches!(param.value, crate::model::EffectValue::Clip(Some(_)))
                            })
                        });
                        listens.then_some(i)
                    })
                    .collect()
            })
            .clone()
    }

    pub(crate) fn playing(&self, lt: f64) -> impl DoubleEndedIterator<Item = &Clip> {
        self.index().live(self, lt).into_iter().flatten()
    }

    pub fn starting_in(
        &self,
        after: crate::time::Rational,
        through: crate::time::Rational,
    ) -> impl Iterator<Item = &Clip> {
        self.index().starting_in(self, after, through)
    }

    pub(crate) fn replace_span(
        &mut self,
        range: std::ops::Range<usize>,
        insert: &[Clip],
    ) -> Option<Vec<Clip>> {
        self.get(range.clone())?;
        let row = Arc::make_mut(&mut self.0);
        if row
            .order
            .get()
            .is_some_and(|order| !order.supports(&row.items, range.clone(), insert))
        {
            row.order.take();
        }
        row.listeners.take();
        row.span.take();
        Some(row.items.splice(range, insert.iter().cloned()).collect())
    }

    pub fn for_picture(&self, picture: super::Shown<'_>, effects: bool) -> Self {
        let part = |original: &Clip| {
            let mut clip = original.clone();
            if !effects {
                clip.fx = false;
                clip.effects.clear();
                clip.graph = None;
            }
            clip.blend = None;
            if self
                .index()
                .joined(self, original, original.place_start, true)
            {
                clip.fade_in.seconds = crate::time::Rational::ZERO;
            }
            if self
                .index()
                .joined(self, original, original.place_end(), false)
            {
                clip.fade_out.seconds = crate::time::Rational::ZERO;
            }
            clip
        };
        match picture {
            super::Shown::Nothing => Self::default(),
            super::Shown::One { clip, .. } => vec![part(clip)].into(),
            super::Shown::Two {
                outgoing, incoming, ..
            } => vec![part(outgoing), part(incoming)].into(),
        }
    }

    pub fn revision(&self) -> Revision {
        Revision(Arc::downgrade(&self.0))
    }

    pub fn unchanged(&self, revision: &Revision) -> bool {
        revision.0.as_ptr() == Arc::as_ptr(&self.0)
    }

    pub fn same_snapshot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn into_vec(self) -> Vec<Clip> {
        Arc::unwrap_or_clone(self.0).items
    }
}

impl PartialEq for Clips {
    fn eq(&self, other: &Self) -> bool {
        self.same_snapshot(other) || self.0.items == other.0.items
    }
}

impl From<Vec<Clip>> for Clips {
    fn from(clips: Vec<Clip>) -> Self {
        Self(Arc::new(Row {
            items: clips,
            order: OnceLock::new(),
            listeners: OnceLock::new(),
            span: OnceLock::new(),
        }))
    }
}

impl FromIterator<Clip> for Clips {
    fn from_iter<I: IntoIterator<Item = Clip>>(iter: I) -> Self {
        Vec::from_iter(iter).into()
    }
}

impl std::ops::Deref for Clips {
    type Target = Vec<Clip>;
    fn deref(&self) -> &Vec<Clip> {
        &self.0.items
    }
}

impl std::ops::DerefMut for Clips {
    fn deref_mut(&mut self) -> &mut Vec<Clip> {
        let row = Arc::make_mut(&mut self.0);
        row.order.take();
        row.listeners.take();
        row.span.take();
        &mut row.items
    }
}

impl IntoIterator for Clips {
    type Item = Clip;
    type IntoIter = std::vec::IntoIter<Clip>;
    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

impl<'a> IntoIterator for &'a Clips {
    type Item = &'a Clip;
    type IntoIter = std::slice::Iter<'a, Clip>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut Clips {
    type Item = &'a mut Clip;
    type IntoIter = std::slice::IterMut<'a, Clip>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

pub fn picture_clip(layer: &crate::model::Layer, id: uuid::Uuid, time: f64) -> Option<&Clip> {
    let crate::model::LayerKind::Sequence { clips } = &layer.kind else {
        return None;
    };
    let lt = crate::time::layer_time(time, layer.start_offset.0);
    clips
        .index()
        .live(clips, lt)
        .into_iter()
        .flatten()
        .find(|c| c.id == id)
}
