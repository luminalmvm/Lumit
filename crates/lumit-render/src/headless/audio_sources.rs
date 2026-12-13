use super::*;
use lumit_core::sequence::ClipSource;
#[cfg(test)]
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Copy)]
struct Channels {
    audio: u32,
    picture: bool,
}

#[cfg(test)]
static SEEDED: LazyLock<Mutex<HashMap<Uuid, PathBuf>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn channels(_item: Uuid, path: &Path) -> Option<Channels> {
    #[cfg(test)]
    if SEEDED
        .lock()
        .is_ok_and(|table| table.get(&_item).is_some_and(|here| here == path))
    {
        return Some(Channels {
            audio: 1,
            picture: false,
        });
    }
    let source = lumit_media::sequence::MediaSource::from(path).stamped();
    source.stamp?;
    let probe = crate::media_index::native_header(&source).ok()?;
    Some(Channels {
        audio: probe.audio_streams().count() as u32,
        picture: probe.video.is_some(),
    })
}

#[cfg(test)]
pub(super) fn seed(item: Uuid, path: PathBuf) {
    if let Ok(mut table) = SEEDED.lock() {
        table.insert(item, path);
    }
}

fn sources(kind: &LayerKind) -> impl Iterator<Item = Uuid> + '_ {
    let (one, clips): (_, &[lumit_core::sequence::Clip]) = match kind {
        LayerKind::Footage { item } | LayerKind::Precomp { comp: item } => (Some(*item), &[]),
        LayerKind::Sequence { clips } => (None, clips),
        _ => (None, &[]),
    };
    one.into_iter()
        .chain(
            clips
                .iter()
                .filter(|clip| clip.audible)
                .filter_map(|clip| match clip.source {
                    ClipSource::Footage(id) | ClipSource::Comp(id) => Some(id),
                    ClipSource::Solid(_) | ClipSource::Adjustment => None,
                }),
        )
}

impl AudioJobsBuilder {
    pub fn layer_has_audio(&mut self, doc: &Document, layer: &lumit_core::model::Layer) -> bool {
        if layer.is_bus() {
            return true;
        }
        let mut pending = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut visit = |id, pending: &mut Vec<Uuid>| {
            if !seen.insert(id) {
                return false;
            }
            match doc.item(id) {
                Some(ProjectItem::Footage(f)) => self.item_has_audio(id, &footage_path(f)),
                Some(ProjectItem::Composition(_)) => {
                    pending.push(id);
                    false
                }
                _ => false,
            }
        };
        if sources(&layer.kind).any(|id| visit(id, &mut pending)) {
            return true;
        }
        while let Some(id) = pending.pop() {
            let Some(comp) = doc.comp(id) else {
                continue;
            };
            let placed = comp.layers.iter().flat_map(|l| sources(&l.kind));
            let reads = comp
                .graph
                .iter()
                .flat_map(|g| &g.nodes)
                .filter_map(|node| match node {
                    lumit_core::comp_graph::GraphNode::Read { item, .. } => Some(*item),
                    _ => None,
                });
            if placed.chain(reads).any(|id| visit(id, &mut pending)) {
                return true;
            }
        }
        false
    }

    pub fn item_audio_streams(&mut self, item: Uuid, path: &Path) -> u32 {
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
