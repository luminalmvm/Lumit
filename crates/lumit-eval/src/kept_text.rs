use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, Weak};

use lumit_core::model::{Composition, Document, Layer, ProjectItem};

const MOST_BYTES: usize = 32 << 20;

type Lists = HashMap<usize, Arc<[u8]>>;

#[derive(Default)]
struct Kept {
    generation: u64,
    comps: HashMap<usize, (Weak<Composition>, Lists)>,
    bytes: usize,
}

static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);

impl Kept {
    fn get(&self, comp: &Arc<Composition>, list: usize) -> Option<Arc<[u8]>> {
        let (_, lists) = self.comps.get(&(Arc::as_ptr(comp) as usize))?;
        lists.get(&list).cloned()
    }

    fn only(&mut self, stays: impl Fn(usize, &Weak<Composition>) -> bool) {
        let bytes = &mut self.bytes;
        self.comps.retain(|at, (comp, lists)| {
            let stays = stays(*at, comp);
            if !stays {
                *bytes -= lists.values().map(|text| text.len()).sum::<usize>();
            }
            stays
        });
    }

    fn keep(&mut self, comp: &Arc<Composition>, list: usize, text: Arc<[u8]>) {
        let at = Arc::as_ptr(comp) as usize;
        if !self.comps.contains_key(&at) {
            self.only(|_, comp| comp.strong_count() > 0);
        }
        if self.bytes + text.len() > MOST_BYTES {
            self.only(|other, _| other == at);
        }
        if self.bytes + text.len() > MOST_BYTES {
            return;
        }
        let (_, lists) = self
            .comps
            .entry(at)
            .or_insert_with(|| (Arc::downgrade(comp), Lists::new()));
        let bytes = text.len();
        if lists.insert(list, text).is_none() {
            self.bytes += bytes;
        }
    }
}

pub fn clear() {
    if let Ok(mut kept) = KEPT.lock() {
        *kept = Kept {
            generation: kept.generation.wrapping_add(1),
            ..Kept::default()
        };
    }
}

pub fn forget_document(doc: &Document) {
    let ids: std::collections::HashSet<_> = doc
        .items
        .iter()
        .filter_map(|item| match item {
            ProjectItem::Composition(comp) => Some(comp.id),
            _ => None,
        })
        .collect();
    if let Ok(mut kept) = KEPT.lock() {
        kept.generation = kept.generation.wrapping_add(1);
        kept.only(|_, owner| owner.upgrade().is_some_and(|comp| !ids.contains(&comp.id)));
    }
}

fn stored<'a, T>(
    (doc, comp, layer): (&'a Document, &Composition, &Layer),
    list: fn(&Layer) -> &[T],
) -> Option<(&'a Arc<Composition>, usize)> {
    let ProjectItem::Composition(own) = doc.item(comp.id)? else {
        return None;
    };
    if !std::ptr::eq(Arc::as_ptr(own), comp) {
        return None;
    }
    if !own
        .layers
        .as_ptr_range()
        .contains(&std::ptr::from_ref(layer))
    {
        return None;
    }
    Some((own, list(layer).as_ptr() as usize))
}

pub(crate) fn feed<T>(
    h: &mut blake3::Hasher,
    of: (&Document, &Composition, &Layer),
    list: fn(&Layer) -> &[T],
    write: impl FnOnce(&mut Vec<u8>) -> serde_json::Result<()>,
) {
    let own = stored(of, list);
    let cached = own.and_then(|(comp, at)| {
        let kept = KEPT.lock().ok()?;
        Some((kept.generation, kept.get(comp, at)))
    });
    if let Some((_, Some(text))) = cached {
        h.update(&text);
        return;
    }
    let mut text = Vec::new();
    let _ = write(&mut text);
    h.update(&text);
    if let (Some((comp, at)), Some((generation, _))) = (own, cached) {
        let text: Arc<[u8]> = text.into();
        if let Ok(mut kept) = KEPT.lock() {
            if kept.generation == generation {
                kept.keep(comp, at, text);
            }
        }
    }
}
