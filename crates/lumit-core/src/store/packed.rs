use super::Journal;
use crate::anim::Property;
use crate::finite::negative_zeros;
use crate::mask::{Mask, PathKeyframe};
use crate::model::EffectInstance;
use crate::ops::Op;
use crate::paint::PaintStroke;
use crate::retime::Interpolation;
use crate::sequence::Clip;
use crate::shape::modifier::ShapeEntry;
use serde::Serialize;
use std::any::Any;
use std::collections::HashMap;
use std::mem::{discriminant, take, Discriminant};
use std::sync::Arc;
use uuid::Uuid;

const LOOK_BACK: usize = 64;

type Owner = (Uuid, Discriminant<Op>);
type Items = Arc<dyn Any + Send + Sync>;
type Lifted = Box<dyn Any>;
type HeldList<T> = Vec<Arc<Held<T>>>;

struct Held<T> {
    item: T,
    path_keys: HeldList<PathKeyframe>,
    negative_zeros: Option<Vec<u32>>,
}

trait Element: Clone + PartialEq + Serialize + Send + Sync + 'static {
    fn id(&self) -> Uuid;

    fn path_keys(&mut self) -> Option<&mut Vec<PathKeyframe>> {
        None
    }

    fn left_out_at_zero(&self) -> Vec<&Property> {
        Vec::new()
    }
}

impl Element for Clip {
    fn id(&self) -> Uuid {
        self.id
    }

    fn left_out_at_zero(&self) -> Vec<&Property> {
        let mut found = vec![&self.gain_db];
        if let Interpolation::Flow(flow) = &self.interpolation {
            found.push(&flow.input_fps);
        }
        found
    }
}

impl Element for EffectInstance {
    fn id(&self) -> Uuid {
        self.id
    }
}

impl Element for PaintStroke {
    fn id(&self) -> Uuid {
        self.id
    }

    fn left_out_at_zero(&self) -> Vec<&Property> {
        vec![&self.start]
    }
}

impl Element for PathKeyframe {
    fn id(&self) -> Uuid {
        Uuid::from_u64_pair(self.time.num() as u64, self.time.den() as u64)
    }
}

impl Element for Mask {
    fn id(&self) -> Uuid {
        self.id
    }

    fn path_keys(&mut self) -> Option<&mut Vec<PathKeyframe>> {
        Some(&mut self.path_keys)
    }

    fn left_out_at_zero(&self) -> Vec<&Property> {
        vec![&self.feather, &self.expansion]
    }
}

impl Element for ShapeEntry {
    fn id(&self) -> Uuid {
        match self {
            Self::Modifier(modifier) => modifier.id,
            Self::Group(group) => group.id,
            Self::Item(item) => item.id,
        }
    }

    fn path_keys(&mut self) -> Option<&mut Vec<PathKeyframe>> {
        match self {
            Self::Item(item) => Some(&mut item.path_keys),
            Self::Modifier(_) | Self::Group(_) => None,
        }
    }

    fn left_out_at_zero(&self) -> Vec<&Property> {
        let item = match self {
            Self::Modifier(_) => return Vec::new(),
            Self::Group(group) => {
                let entries = group.entries.iter();
                return entries.flat_map(Self::left_out_at_zero).collect();
            }
            Self::Item(item) => item,
        };
        let mut found = vec![
            &item.dash_offset,
            &item.gradient_start_x,
            &item.gradient_start_y,
            &item.gradient_end_x,
            &item.gradient_end_y,
            &item.gradient_start_position,
            &item.gradient_highlight,
            &item.gradient_highlight_angle,
        ];
        if let Some(ramp) = &item.stroke_gradient {
            found.extend([
                &ramp.start_x,
                &ramp.start_y,
                &ramp.end_x,
                &ramp.end_y,
                &ramp.start_position,
                &ramp.highlight,
                &ramp.highlight_angle,
            ]);
        }
        if let Some(ends) = &item.stroke_ends {
            found.push(&ends.cap_roundness);
        }
        found
    }
}

fn same<T>(a: &[Arc<Held<T>>], b: &[Arc<Held<T>>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b))
}

fn hold<T: Element>(item: &mut T, known: Option<&Arc<Held<T>>>) -> Arc<Held<T>> {
    let mut keys = item.path_keys().map(take).unwrap_or_default();
    let known_keys = known.map(|known| known.path_keys.as_slice());
    let path_keys = share(&mut keys, known_keys.unwrap_or_default());
    let zeros = negative_zeros(&(&*item, item.left_out_at_zero()));
    let unchanged = known.filter(|known| {
        zeros.is_some()
            && known.negative_zeros == zeros
            && known.item == *item
            && same(&known.path_keys, &path_keys)
    });
    let held = match unchanged {
        Some(known) => Arc::clone(known),
        None => Arc::new(Held {
            item: item.clone(),
            path_keys,
            negative_zeros: zeros,
        }),
    };
    if let Some(place) = item.path_keys() {
        *place = keys;
    }
    held
}

fn share<T: Element>(items: &mut [T], known: &[Arc<Held<T>>]) -> HeldList<T> {
    let places: HashMap<Uuid, &Arc<Held<T>>> =
        known.iter().map(|held| (held.item.id(), held)).collect();
    items
        .iter_mut()
        .map(|item| {
            let known = places.get(&item.id()).copied();
            hold(item, known)
        })
        .collect()
}

fn whole<T: Element>(held: &Arc<Held<T>>) -> T {
    let mut item = held.item.clone();
    if let Some(keys) = item.path_keys() {
        *keys = held.path_keys.iter().map(whole).collect();
    }
    item
}

trait List {
    fn hold(&mut self, known: Option<&Items>) -> (Items, Lifted);
    fn put_back(&mut self, lifted: Lifted);
    fn fill(&mut self, items: &Items);
}

impl<T: Element> List for Vec<T> {
    fn hold(&mut self, known: Option<&Items>) -> (Items, Lifted) {
        let list = known.and_then(|known| known.downcast_ref::<HeldList<T>>());
        let held = share(self, list.map(Vec::as_slice).unwrap_or_default());
        let items: Items = match known {
            Some(known) if list.is_some_and(|list| same(list, &held)) => Arc::clone(known),
            _ => Arc::new(held),
        };
        (items, Box::new(take(self)))
    }

    fn put_back(&mut self, lifted: Lifted) {
        if let Ok(list) = lifted.downcast::<Self>() {
            *self = *list;
        }
    }

    fn fill(&mut self, items: &Items) {
        if let Some(held) = items.downcast_ref::<HeldList<T>>() {
            *self = held.iter().map(whole).collect();
        }
    }
}

fn lists_in(op: &mut Op) -> Vec<(Owner, &mut dyn List)> {
    let mut found = Vec::new();
    find_lists(op, &mut found);
    found
}

fn find_lists<'a>(op: &'a mut Op, found: &mut Vec<(Owner, &'a mut dyn List)>) {
    let kind = discriminant(op);
    let (owner, list): (Uuid, &'a mut dyn List) = match op {
        Op::Batch { ops } => {
            for op in ops {
                find_lists(op, found);
            }
            return;
        }
        Op::SetSequenceClips { layer, clips, .. } => (*layer, clips),
        Op::SetLayerMasks { layer, masks, .. } => (*layer, masks),
        Op::SetLayerPaint { layer, strokes, .. } => (*layer, strokes),
        Op::SetShapeContents {
            layer, contents, ..
        } => (*layer, contents),
        Op::SetLayerEffects { layer, effects, .. } => (*layer, effects),
        Op::SetLayerStyles { layer, styles, .. } => (*layer, styles),
        Op::SetGroupEffects { group, effects, .. } => (*group, effects),
        _ => return,
    };
    found.push(((owner, kind), list));
}

fn pack<'a>(
    op: &mut Op,
    known: impl IntoIterator<Item = &'a Packed>,
) -> (Vec<(Owner, Items)>, Vec<Lifted>) {
    let lists = lists_in(op);
    let mut near: HashMap<Owner, Option<Items>> =
        lists.iter().map(|(owner, _)| (*owner, None)).collect();
    let mut missing = near.len();
    for packed in known {
        if missing == 0 {
            break;
        }
        for (owner, items) in packed.lists.iter().rev() {
            if let Some(place) = near.get_mut(owner).filter(|place| place.is_none()) {
                *place = Some(Arc::clone(items));
                missing -= 1;
            }
        }
    }
    lists
        .into_iter()
        .map(|(owner, list)| {
            let place = near.entry(owner).or_default();
            let (items, lifted) = list.hold(place.as_ref());
            *place = Some(Arc::clone(&items));
            ((owner, items), lifted)
        })
        .unzip()
}

pub(super) struct Packed {
    op: Op,
    lists: Vec<(Owner, Items)>,
}

impl Packed {
    fn clip_lists(&self) -> impl DoubleEndedIterator<Item = (Uuid, &HeldList<Clip>)> {
        self.lists
            .iter()
            .filter_map(|((id, _), items)| Some((*id, items.downcast_ref::<HeldList<Clip>>()?)))
    }

    pub(super) fn clip_changes<'a>(
        &'a self,
        inverse: &'a Self,
    ) -> impl Iterator<Item = (Uuid, Uuid, super::timeline::Change)> + 'a {
        self.clip_lists()
            .zip(inverse.clip_lists().rev())
            .map(|((id, new), (prior, old))| {
                let start = new
                    .iter()
                    .zip(old)
                    .take_while(|(a, b)| Arc::ptr_eq(a, b))
                    .count();
                let tail = new[start..]
                    .iter()
                    .rev()
                    .zip(old[start..].iter().rev())
                    .take_while(|(a, b)| Arc::ptr_eq(a, b))
                    .count();
                (
                    id,
                    prior,
                    super::timeline::Change {
                        start,
                        removed: old.len() - start - tail,
                        inserted: new.len() - start - tail,
                    },
                )
            })
    }

    pub(super) fn bare(&self) -> &Op {
        &self.op
    }

    pub(super) fn new<'a>(mut op: Op, known: impl IntoIterator<Item = &'a Self>) -> Self {
        let (lists, _) = pack(&mut op, known);
        Self { op, lists }
    }

    pub(super) fn copy<'a>(op: &mut Op, known: impl IntoIterator<Item = &'a Self>) -> Self {
        let (lists, lifted) = pack(op, known);
        let bare = op.clone();
        for ((_, list), lifted) in lists_in(op).into_iter().zip(lifted) {
            list.put_back(lifted);
        }
        Self { op: bare, lists }
    }

    pub(super) fn unpack(&self) -> Op {
        let mut op = self.op.clone();
        for ((_, list), (_, items)) in lists_in(&mut op).into_iter().zip(&self.lists) {
            list.fill(items);
        }
        op
    }

    pub(super) fn batch(parts: impl IntoIterator<Item = Self>) -> Self {
        let mut lists = Vec::new();
        let ops = parts
            .into_iter()
            .map(|part| {
                lists.extend(part.lists);
                part.op
            })
            .collect();
        Self {
            op: Op::Batch { ops },
            lists,
        }
    }
}

impl Journal {
    pub(super) fn latest(&self) -> impl Iterator<Item = &Packed> {
        let group = self.group.as_deref().unwrap_or_default().iter().rev();
        let steps = self.undo.iter().rev().take(LOOK_BACK);
        group.chain(steps).map(|step| &step.op)
    }
}

impl super::DocumentStore {
    pub fn update_media(
        &self,
        mut replacements: HashMap<Uuid, (crate::model::MediaRef, crate::model::MediaRef)>,
    ) {
        if replacements.is_empty() {
            return;
        }
        let _journal = self.journal.lock();
        let mut doc = crate::model::Document::clone(&self.snapshot());
        for (id, media) in doc.media_references_mut() {
            if let Some((before, after)) = replacements.remove(&id) {
                if *media == before {
                    *media = after;
                }
            }
        }
        self.current.store(Arc::new(doc));
    }
}
