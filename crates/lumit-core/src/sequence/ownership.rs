use super::Clip;
use crate::model::dependencies::{references, Reference};
use crate::model::{Composition, Document, ProjectItem};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const ARTWORK: &str = "placement_artwork";

pub fn is_artwork(comp: &Composition) -> bool {
    comp.extra.get(ARTWORK).and_then(|v| v.as_bool()) == Some(true)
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
            ProjectItem::Composition(comp) => Some(comp),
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
    fn placement(before: &Clip, after: &Clip) -> Self {
        fn effects(clip: &Clip) -> impl Iterator<Item = Uuid> + '_ {
            clip.effects
                .iter()
                .chain(&clip.inputs)
                .chain(
                    clip.grade_versions
                        .iter()
                        .flat_map(|v| &v.versions)
                        .flat_map(|v| &v.effects),
                )
                .map(|e| e.id)
        }
        let mut ids: Vec<_> = effects(before)
            .zip(effects(after))
            .chain(
                before
                    .transition
                    .as_ref()
                    .zip(after.transition.as_ref())
                    .map(|(a, b)| (a.id, b.id)),
            )
            .chain(before.link.zip(after.link))
            .chain(before.group.zip(after.group))
            .filter(|(a, b)| a != b)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        Self {
            source: before.id,
            copy: after.id,
            ids,
        }
    }
}

type Boundary = std::collections::BTreeMap<(Uuid, crate::time::Rational), Uuid>;

#[derive(Default)]
pub struct Divisions {
    links: Boundary,
    groups: Boundary,
    pub copies: Vec<CopyMap>,
    pub artwork: Option<CopyMap>,
}

impl Divisions {
    pub fn separate(&mut self, right: &mut Clip, at: crate::time::Rational) {
        if let Some(link) = right.link {
            right.link = Some(*self.links.entry((link, at)).or_insert_with(Uuid::now_v7));
        }
    }

    pub fn split(&mut self, clip: &Clip, at: crate::time::Rational) -> Option<(Clip, Clip)> {
        let (left, mut right) = clip.cut(at)?;
        self.separate(&mut right, at);
        if let Some(group) = right.group {
            right.group = Some(*self.groups.entry((group, at)).or_insert_with(Uuid::now_v7));
        }
        self.copies.push(CopyMap::placement(clip, &left));
        self.copies.push(CopyMap::placement(clip, &right));
        Some((left, right))
    }

    pub fn duplicate<'a>(&mut self, clips: impl Iterator<Item = &'a mut Clip>) {
        let mut links = HashMap::new();
        let mut groups = HashMap::new();
        for clip in clips {
            let before = clip.clone();
            clip.renew();
            clip.link = clip
                .link
                .map(|id| *links.entry(id).or_insert_with(Uuid::now_v7));
            clip.group = clip
                .group
                .map(|id| *groups.entry(id).or_insert_with(Uuid::now_v7));
            self.copies.push(CopyMap::placement(&before, clip));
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
                    out.push(left);
                }
                if let Some(mut right) = c.trim_start(end) {
                    right.renew();
                    self.separate(&mut right, end);
                    right.fade_in = super::Fade::default();
                    right.transition = None;
                    self.copies.push(CopyMap::placement(c, &right));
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
