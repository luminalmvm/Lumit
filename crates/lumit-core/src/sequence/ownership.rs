use super::Clip;
use crate::model::dependencies::{references, Reference};
use crate::model::{Composition, Document, ProjectItem};
use crate::time::Rational;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const ARTWORK: &str = "placement_artwork";

pub fn is_artwork(comp: &Composition) -> bool {
    comp.extra.get(ARTWORK).and_then(|v| v.as_bool()) == Some(true)
}

pub fn artwork_layer(comp: &Composition) -> Option<&crate::model::Layer> {
    if !is_artwork(comp) {
        return None;
    }
    comp.layers
        .iter()
        .find(|l| l.extra.get(ARTWORK).and_then(|v| v.as_bool()) == Some(true))
}

impl ProjectItem {
    pub fn is_private_artwork(&self) -> bool {
        matches!(self, Self::Composition(c) if is_artwork(c))
    }
}

impl Document {
    pub fn project_items(&self) -> impl Iterator<Item = &ProjectItem> {
        self.items.iter().filter(|item| !item.is_private_artwork())
    }

    pub fn project_roots(&self) -> impl Iterator<Item = &ProjectItem> {
        let mut filed = HashSet::new();
        for item in &self.items {
            if let ProjectItem::Folder(folder) = item {
                filed.extend(folder.children.iter().copied());
            }
        }
        self.project_items()
            .filter(move |item| !filed.contains(&item.id()))
    }

    pub fn project_compositions(&self) -> impl Iterator<Item = &Composition> {
        self.project_items().filter_map(|item| match item {
            ProjectItem::Composition(comp) => Some(comp.as_ref()),
            _ => None,
        })
    }

    pub fn project_composition(&self, key: &str) -> Option<&Composition> {
        Uuid::try_parse(key)
            .ok()
            .and_then(|id| self.comp(id))
            .filter(|c| !is_artwork(c))
            .or_else(|| self.project_compositions().find(|c| c.name == key))
    }
}

impl Clip {
    pub fn component_link(&self) -> Option<Uuid> {
        self.link.filter(|_| !self.linked_by_user)
    }

    pub fn same_stretch(&self, other: &Self) -> bool {
        self.id != other.id
            && self.shares_placement(other)
            && self.place_start == other.place_start
            && self.place_duration == other.place_duration
            && self.source_in == other.source_in
            && self.source_out == other.source_out
            && self.retime == other.retime
    }

    pub fn shares_placement(&self, other: &Self) -> bool {
        self.id == other.id
            || (self.component_link().is_some()
                && self.component_link() == other.component_link()
                && self.source == other.source
                && self.adjustment_coverage == other.adjustment_coverage)
    }
}

pub fn count_uses(doc: &Document, wanted: Uuid, include_dependencies: bool, limit: u32) -> u32 {
    let mut count = 0u32;
    for item in &doc.items {
        let ProjectItem::Composition(comp) = item else {
            continue;
        };
        let mut seen = HashSet::new();
        for (id, kind) in references(comp) {
            if id != wanted {
                continue;
            }
            match kind {
                Reference::Placement(Some(link)) if !seen.insert(link) => continue,
                Reference::Placement(_) => {}
                _ if !include_dependencies => continue,
                _ => {}
            }
            count = count.saturating_add(1);
            if count >= limit {
                return count;
            }
        }
    }
    count
}

pub fn unused_artwork(doc: &Document) -> HashSet<Uuid> {
    let mut owned: HashMap<_, _> = doc
        .items
        .iter()
        .filter_map(|item| match item {
            ProjectItem::Composition(c) if is_artwork(c) => Some((c.id, c)),
            _ => None,
        })
        .collect();
    if owned.is_empty() {
        return HashSet::new();
    }
    let mut pending = Vec::new();
    for root in doc.project_compositions() {
        pending.push(root);
        while let Some(comp) = pending.pop() {
            for (id, _) in references(comp) {
                if let Some(nested) = owned.remove(&id) {
                    pending.push(nested);
                }
            }
        }
    }
    owned.into_keys().collect()
}

pub struct CopyMap {
    pub source: Uuid,
    pub copy: Uuid,
    pub ids: Vec<(Uuid, Uuid)>,
}

impl CopyMap {
    fn renew(clip: &mut Clip) -> Self {
        let source = clip.id;
        let ids = crate::edits::identity::renew_clip(clip)
            .into_iter()
            .collect();
        Self {
            source,
            copy: clip.id,
            ids,
        }
    }

    fn coupled(mut self, previous: (Option<Uuid>, Option<Uuid>), clip: &Clip) -> Self {
        self.ids
            .extend(previous.0.zip(clip.link).filter(|(a, b)| a != b));
        self.ids
            .extend(previous.1.zip(clip.group).filter(|(a, b)| a != b));
        self.ids.sort_unstable();
        self
    }
}

type Boundary = std::collections::BTreeMap<(Uuid, crate::time::Rational), Uuid>;

pub struct Division {
    pub source: Uuid,
    pub left: Uuid,
    pub right: Uuid,
}

#[derive(Default)]
pub struct Divisions {
    sound_parents: HashMap<Uuid, HashMap<Uuid, Uuid>>,
    links: Boundary,
    groups: Boundary,
    overwritten: std::collections::BTreeMap<crate::time::Rational, crate::edits::identity::Remap>,
    pub copies: Vec<CopyMap>,
    pub artwork: Option<CopyMap>,
}

impl Divisions {
    fn separate(&mut self, right: &mut Clip, at: crate::time::Rational) {
        if let Some(link) = right.link {
            right.link = Some(*self.links.entry((link, at)).or_insert_with(Uuid::now_v7));
        }
    }

    fn split(&mut self, clip: &Clip, at: Rational, edge: Rational) -> Option<(Clip, Clip)> {
        let (mut left, mut right) = clip.halves(at)?;
        let prior = (clip.link, clip.group);
        self.copies
            .push(CopyMap::renew(&mut left).coupled(prior, &left));
        let copy = CopyMap::renew(&mut right);
        self.separate(&mut right, edge);
        if let Some(group) = right.group {
            right.group = Some(
                *self
                    .groups
                    .entry((group, edge))
                    .or_insert_with(Uuid::now_v7),
            );
        }
        self.copies.push(copy.coupled(prior, &right));
        Some((left, right))
    }

    pub fn split_at(
        &mut self,
        rows: &mut [super::edit::Row],
        boundary: impl Fn(usize, &Clip) -> Option<crate::time::Rational>,
    ) -> Option<Vec<Division>> {
        self.split_on(rows, None, boundary)
    }

    pub fn split_on(
        &mut self,
        rows: &mut [super::edit::Row],
        shown: Option<(Rational, &[Rational])>,
        boundary: impl Fn(usize, &Clip) -> Option<Rational>,
    ) -> Option<Vec<Division>> {
        let mut pieces = Vec::new();
        let mut heads = HashMap::new();
        let mut tails = HashMap::new();
        let mut changes = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (i, clip) in row.clips.iter().enumerate() {
                let Some(at) = boundary(r, clip) else {
                    continue;
                };
                if clip.place_start >= at || clip.place_end() <= at {
                    continue;
                }
                let edge = shown.map_or(at, |(edge, _)| edge);
                let (left, right) = self.split(clip, at, edge)?;
                heads.insert(clip.id, left.id);
                tails.insert(clip.id, right.id);
                if row.audio_only {
                    let parents = self.sound_parents.entry(row.id).or_default();
                    parents.insert(left.id, clip.id);
                    parents.insert(right.id, clip.id);
                }
                changes.push(Division {
                    source: clip.id,
                    left: left.id,
                    right: right.id,
                });
                pieces.push((r, i, left, right));
            }
        }
        for (r, i, mut left, mut right) in pieces.into_iter().rev() {
            if changes.len() > 1 {
                crate::edits::identity::connect_clip(&mut left, &heads);
                crate::edits::identity::connect_clip(&mut right, &tails);
            }
            let row = &mut rows[r];
            row.exclude_from_ripple = false;
            row.clips.splice(i..=i, [left, right]);
        }
        if !self.groups.is_empty() {
            self.regroup_later(rows, shown);
        }
        if !self.links.is_empty() {
            self.relink_whole(rows, &changes);
        }
        Some(changes)
    }

    fn relink_whole(&self, rows: &mut [super::edit::Row], cut: &[Division]) {
        let parts: HashSet<_> = cut.iter().flat_map(|c| [c.left, c.right]).collect();
        let mut spans: HashMap<Uuid, Vec<_>> = HashMap::new();
        for clip in rows.iter().flat_map(|row| &row.clips) {
            if let Some(link) = clip.link.filter(|_| parts.contains(&clip.id)) {
                let span = (clip.place_start, clip.place_end());
                spans.entry(link).or_default().push(span);
            }
        }
        let mut later: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for ((old, _), new) in &self.links {
            if spans.contains_key(old) && spans.contains_key(new) {
                later.entry(*old).or_default().push(*new);
            }
        }
        for row in rows.iter_mut().filter(|row| !row.locked) {
            for i in 0..row.clips.len() {
                let clip = &row.clips[i];
                let Some((link, later)) = clip.link.and_then(|l| Some((l, later.get(&l)?))) else {
                    continue;
                };
                if parts.contains(&clip.id) {
                    continue;
                }
                let (start, end) = (clip.place_start.to_f64(), clip.place_end().to_f64());
                let shared = |link: &Uuid| {
                    let spans = spans.get(link).into_iter().flatten();
                    spans
                        .map(|(a, b)| b.to_f64().min(end) - a.to_f64().max(start))
                        .fold(0.0, f64::max)
                };
                let mut best = (shared(&link), link);
                for new in later {
                    let under = shared(new);
                    if under > best.0 {
                        best = (under, *new);
                    }
                }
                if best.1 != link {
                    row.clips[i].link = Some(best.1);
                }
            }
        }
    }

    fn regroup_later(&self, rows: &mut [super::edit::Row], shown: Option<(Rational, &[Rational])>) {
        for (r, row) in rows.iter_mut().enumerate().filter(|(_, row)| !row.locked) {
            for i in 0..row.clips.len() {
                let clip = &row.clips[i];
                let Some(group) = clip.group else { continue };
                if let Some((edge, times)) = shown {
                    if times.get(r).is_some_and(|&at| clip.place_start >= at) {
                        if let Some(&new) = self.groups.get(&(group, edge)) {
                            row.clips[i].group = Some(new);
                        }
                    }
                    continue;
                }
                let until = (group, clip.place_start);
                let later = self.groups.range(..=until).next_back();
                if let Some((_, &new)) = later.filter(|((old, _), _)| *old == group) {
                    row.clips[i].group = Some(new);
                }
            }
        }
    }

    pub fn duplicate<'a>(&mut self, clips: impl Iterator<Item = &'a mut Clip>) {
        let mut ids = HashMap::new();
        let mut assigned = Vec::with_capacity(clips.size_hint().0);
        for clip in clips {
            let prior = (clip.link, clip.group);
            let copy = CopyMap::renew(clip);
            ids.insert(copy.source, copy.copy);
            let data = &mut **clip;
            for id in data.link.iter_mut().chain(&mut data.group) {
                *id = *ids.entry(*id).or_insert_with(Uuid::now_v7);
            }
            self.copies.push(copy.coupled(prior, clip));
            assigned.push(clip);
        }
        for clip in assigned {
            crate::edits::identity::connect_clip(clip, &ids);
        }
    }

    pub fn connect(
        &self,
        comp: &Composition,
        rows: &mut [super::edit::Row],
        ops: &mut Vec<crate::ops::Op>,
    ) -> Result<(), super::edit::EditError> {
        self.connect_overwrites(rows);
        if !self.sound_parents.is_empty() {
            super::edit::cues::Destinations::divided(rows, &self.sound_parents)
                .follow_existing(comp, rows, ops)?;
        }
        Ok(())
    }

    pub(super) fn connect_overwrites(&self, rows: &mut [super::edit::Row]) {
        if self.overwritten.values().all(|parts| parts.len() < 2) {
            return;
        }
        let origins: HashMap<_, _> = self
            .overwritten
            .values()
            .flat_map(|parts| parts.iter().map(move |(&from, &to)| (to, (from, parts))))
            .collect();
        let mut path = Vec::new();
        for row in rows {
            for &i in row.clips.listeners().iter() {
                let mut id = row.clips[i].id;
                while let Some(&(parent, parts)) = origins.get(&id) {
                    path.push(parts);
                    id = parent;
                }
                for parts in path.drain(..).rev() {
                    crate::edits::identity::connect_clip(&mut row.clips[i], parts);
                }
            }
        }
    }

    pub fn overwrite(&mut self, clips: &[Clip], dropped: Uuid) -> Vec<Clip> {
        let Some(over) = clips.iter().find(|c| c.id == dropped) else {
            return clips.to_vec();
        };
        let (start, end) = (over.place_start, over.place_end());
        let mut out = Vec::with_capacity(clips.len() + 1);
        for c in clips {
            if c.id == dropped {
                out.push(c.clone());
                continue;
            }
            if c.place_end() <= start || c.place_start >= end {
                out.push(c.clone());
                continue;
            }
            if c.place_start >= start && c.place_end() <= end {
                continue;
            }
            if c.place_start < start && c.place_end() > end {
                if let Some(mut left) = c.trim_end(start) {
                    left.fade_out = super::Fade::default();
                    left.edges[1] = None;
                    out.push(left);
                }
                if let Some(mut right) = c.trim_start(end) {
                    right.fade_in = super::Fade::default();
                    right.transition = None;
                    right.edges[0] = None;
                    let copy = CopyMap::renew(&mut right);
                    self.separate(&mut right, end);
                    self.overwritten
                        .entry(end)
                        .or_default()
                        .insert(c.id, right.id);
                    self.copies.push(copy.coupled((c.link, c.group), &right));
                    out.push(right);
                }
                continue;
            }
            let trimmed = if c.place_start < start {
                c.trim_end(start)
            } else {
                c.trim_start(end)
            };
            if let Some(trimmed) = trimmed {
                out.push(trimmed);
            }
        }
        out.sort_by_key(|c| c.place_start);
        out
    }
}
