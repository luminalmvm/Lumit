use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, Weak};

use lumit_core::model::{Composition, Document, Layer, ProjectItem};

const MOST_BYTES: usize = 32 << 20;

type Lists = HashMap<usize, Arc<[u8]>>;

#[derive(Default)]
struct Kept {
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

fn stored<'a, T: PartialEq>(
    (doc, comp, layer): (&'a Document, &Composition, &Layer),
    list: fn(&Layer) -> &[T],
) -> Option<(&'a Arc<Composition>, usize)> {
    let ProjectItem::Composition(own) = doc.item(comp.id)? else {
        return None;
    };
    if !std::ptr::eq(Arc::as_ptr(own), comp) {
        return None;
    }
    let from = if own
        .layers
        .as_ptr_range()
        .contains(&std::ptr::from_ref(layer))
    {
        list(layer)
    } else {
        let copied = |l: &&Layer| l.id == layer.id && list(l) == list(layer);
        list(own.layers.iter().find(copied)?)
    };
    Some((own, from.as_ptr() as usize))
}

pub(crate) fn feed<T: PartialEq>(
    h: &mut blake3::Hasher,
    of: (&Document, &Composition, &Layer),
    list: fn(&Layer) -> &[T],
    write: impl FnOnce() -> serde_json::Result<Vec<u8>>,
) {
    let own = stored(of, list);
    if let Some(text) = own.and_then(|(comp, at)| KEPT.lock().ok()?.get(comp, at)) {
        h.update(&text);
        return;
    }
    let text = write().unwrap_or_default();
    h.update(&text);
    if let Some((comp, at)) = own {
        let text: Arc<[u8]> = text.into();
        if let Ok(mut kept) = KEPT.lock() {
            kept.keep(comp, at, text);
        }
    }
}
