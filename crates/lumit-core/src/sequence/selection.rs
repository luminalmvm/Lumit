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
    for c in clips {
        if seen.contains(&c.id) {
            remaining = remaining.checked_sub(1)?;
        }
        if linked && (c.link.is_some() || c.group.is_some()) {
            connections.insert(c.id, (c.link, c.group));
            for tie in c.link.into_iter().chain(c.group) {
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
        if let Some((link, group)) = connections.get(&ids[i]) {
            for tie in link.iter().chain(group) {
                if let Some(group) = members.remove(tie) {
                    ids.extend(group.into_iter().filter(|id| seen.insert(*id)));
                }
            }
        }
        i += 1;
    }
    Some(ids)
}
