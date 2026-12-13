use super::Clip;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub fn resolve<'a>(
    clips: impl Iterator<Item = &'a Clip>,
    request: &[Uuid],
    linked: bool,
) -> Option<Vec<Uuid>> {
    let mut seen = HashSet::with_capacity(request.len());
    let mut ids: Vec<_> = request
        .iter()
        .copied()
        .filter(|id| seen.insert(*id))
        .collect();
    let mut remaining = seen.len();
    let mut members = HashMap::<_, Vec<_>>::new();
    let mut connections = HashMap::new();
    let ties = |pair: [Option<Uuid>; 2]| {
        pair.into_iter()
            .enumerate()
            .filter_map(|(kind, value)| value.map(|id| (kind, id)))
    };
    for c in clips {
        if seen.contains(&c.id) {
            remaining = remaining.checked_sub(1)?;
        }
        if linked && (c.link.is_some() || c.group.is_some()) {
            let pair = [c.link, c.group];
            connections.insert(c.id, pair);
            for tie in ties(pair) {
                members.entry(tie).or_default().push(c.id);
            }
        }
        if !linked && remaining == 0 {
            break;
        }
    }
    if remaining != 0 {
        return None;
    }
    let mut i = 0;
    while i < ids.len() {
        if let Some(&pair) = connections.get(&ids[i]) {
            for tie in ties(pair) {
                if let Some(group) = members.remove(&tie) {
                    ids.extend(group.into_iter().filter(|id| seen.insert(*id)));
                }
            }
        }
        i += 1;
    }
    Some(ids)
}

pub fn components<'a>(
    clips: impl Iterator<Item = &'a Clip>,
    ids: &[Uuid],
) -> Option<Vec<(Uuid, Vec<Uuid>)>> {
    let mut wanted: HashMap<_, _> = ids.iter().map(|&id| (id, None)).collect();
    let mut by_link: HashMap<Uuid, Vec<&Clip>> = HashMap::new();
    for clip in clips {
        if let Some(item) = wanted.get_mut(&clip.id) {
            *item = Some(clip);
        }
        if let Some(link) = clip.component_link() {
            by_link.entry(link).or_default().push(clip);
        }
    }
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for id in ids {
        if !seen.insert(*id) {
            continue;
        }
        let clip = wanted.get(id).copied().flatten()?;
        let peers = clip
            .component_link()
            .and_then(|link| by_link.get(&link))
            .into_iter()
            .flatten()
            .filter(|other| clip.shares_placement(other) && seen.insert(other.id))
            .map(|other| other.id)
            .collect();
        result.push((*id, peers));
    }
    Some(result)
}
