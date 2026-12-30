use super::*;
use lumit_core::sequence::ClipSource;
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Copy)]
struct Channels {
    audio: u32,
    picture: bool,
}

static LAST: LazyLock<Mutex<HashMap<Uuid, (PathBuf, Channels)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(test)]
static SEEDED: LazyLock<Mutex<HashMap<Uuid, PathBuf>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn last_read(item: Uuid, path: &Path) -> Option<Channels> {
    let last = LAST.lock().ok()?;
    last.get(&item).filter(|l| l.0 == path).map(|l| l.1)
}

fn channels(item: Uuid, path: &Path) -> Option<Channels> {
    #[cfg(test)]
    if SEEDED
        .lock()
        .is_ok_and(|table| table.get(&item).is_some_and(|here| here == path))
    {
        return Some(Channels {
            audio: 1,
            picture: false,
        });
    }
    let mut source = lumit_media::sequence::MediaSource::from(path).stamped();
    source.stamp = source.stamp.or_else(|| source.refresh_stamp());
    if source.stamp.is_none() {
        return last_read(item, path);
    }
    let probe = crate::media_index::native_header(&source).ok()?;
    let found = Channels {
        audio: probe.audio_streams().count() as u32,
        picture: probe.video.is_some(),
    };
    if let Ok(mut last) = LAST.lock() {
        last.insert(item, (path.to_owned(), found));
    }
    Some(found)
}

#[cfg(test)]
pub(super) fn seed(item: Uuid, path: PathBuf) {
    if let Ok(mut table) = SEEDED.lock() {
        table.insert(item, path);
    }
}

/// The compositions already looked in, each in the document it was read from.
type Seen = Vec<(Arc<Document>, Uuid, usize)>;

fn look_in(doc: &Arc<Document>, comp: Uuid, depth: usize, seen: &mut Seen) {
    let seen_already = |(d, c, _): &(Arc<Document>, Uuid, usize)| *c == comp && Arc::ptr_eq(d, doc);
    if depth <= lumit_core::nesting::MOST_NESTED && !seen.iter().any(seen_already) {
        seen.push((Arc::clone(doc), comp, depth));
    }
}

impl AudioJobsBuilder {
    /// Whether this layer could make a sound, which is when its row shows a
    /// mute switch. The audible and solo switches are left out of it, or one
    /// pressed could never be pressed back.
    pub fn layer_has_audio(
        &mut self,
        doc: &Arc<Document>,
        layer: &lumit_core::model::Layer,
    ) -> bool {
        let owner = doc.items.iter().find_map(|item| match item {
            ProjectItem::Composition(c) if c.layers.iter().any(|l| l.id == layer.id) => Some(c),
            _ => None,
        });
        let mut seen = Seen::new();
        if layer.is_bus() || self.could_sound(doc, owner.map(|c| &**c), layer, 1, &mut seen) {
            return true;
        }
        let mut next = 0;
        while let Some((doc, comp, depth)) = seen.get(next).cloned() {
            if self.comp_has_audio(&doc, comp, depth, &mut seen) {
                return true;
            }
            next += 1;
        }
        false
    }

    fn could_sound(
        &mut self,
        doc: &Arc<Document>,
        owner: Option<&Composition>,
        layer: &lumit_core::model::Layer,
        depth: usize,
        seen: &mut Seen,
    ) -> bool {
        use lumit_core::template::placed;
        let first = layer.in_point.0.to_f64();
        let local = |at: f64| lumit_core::time::layer_time(at, layer.start_offset.0);
        let start = layer.start_offset.0.to_f64();
        let file = |own: &mut Self, item: Uuid| match doc.item(item) {
            Some(ProjectItem::Footage(f)) => own.item_has_audio(item, &footage_path(f)),
            _ => false,
        };
        match &layer.kind {
            LayerKind::Footage { item } => file(self, *item),
            LayerKind::Precomp { comp } => {
                // A copy of a template sounds as its own values make it.
                let made =
                    owner.and_then(|o| placed::for_layer(doc, o, layer, local(first), first, None));
                look_in(made.as_ref().unwrap_or(doc), *comp, depth + 1, seen);
                false
            }
            LayerKind::Sequence { clips } => {
                clips
                    .iter()
                    .filter(|clip| clip.audible)
                    .any(|clip| match clip.source {
                        ClipSource::Footage(item) => file(self, item),
                        ClipSource::Comp(comp) => {
                            let at = clip.place_start.to_f64();
                            let made = owner.and_then(|o| {
                                placed::for_clip(doc, o, layer, clip, at, at + start)
                            });
                            look_in(made.as_ref().unwrap_or(doc), comp, depth + 1, seen);
                            false
                        }
                        ClipSource::Solid(_) | ClipSource::Adjustment => false,
                    })
            }
            _ => false,
        }
    }

    fn comp_has_audio(
        &mut self,
        doc: &Arc<Document>,
        id: Uuid,
        depth: usize,
        seen: &mut Seen,
    ) -> bool {
        let Some(nested) = doc.comp(id) else {
            return false;
        };
        // A node graph has no layers, so what could sound is its Read boxes,
        // every one of them, so rewiring it never makes the switch come and go.
        let mut boxes = nested.graph.iter().flat_map(|graph| &graph.nodes);
        nested
            .layers
            .iter()
            .any(|l| self.could_sound(doc, Some(nested), l, depth, seen))
            || boxes.any(|node| {
                let lumit_core::comp_graph::GraphNode::Read { id, item, .. } = node else {
                    return false;
                };
                let item = doc.item(*item);
                let read = item.and_then(|i| lumit_core::comp_graph::read_layer(*id, i, nested));
                read.is_some_and(|l| self.could_sound(doc, Some(nested), &l, depth, seen))
            })
    }

    pub fn item_audio_streams(&mut self, item: Uuid, path: &Path) -> u32 {
        if self.from_memory {
            return last_read(item, path).map_or(1, |c| c.audio);
        }
        let now = SoundSource::file(path);
        if !now.is_there() {
            self.asked = None;
        }
        if let Some(asked) = &mut self.asked {
            asked.insert(now);
        }
        channels(item, path).map_or(0, |c| c.audio)
    }

    fn item_has_audio(&mut self, item: Uuid, path: &Path) -> bool {
        self.item_audio_streams(item, path) > 0
    }

    pub fn sound_without_picture(&self, doc: &Document, item: Uuid) -> bool {
        let Some(ProjectItem::Footage(footage)) = doc.item(item) else {
            return false;
        };
        channels(item, &footage_path(footage)).is_some_and(|c| c.audio > 0 && !c.picture)
    }
}
