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

impl AudioJobsBuilder {
    pub fn layer_has_audio(&mut self, doc: &Document, layer: &lumit_core::model::Layer) -> bool {
        layer.is_bus() || self.kind_has_audio(doc, &layer.kind, &mut Vec::new())
    }

    fn kind_has_audio(
        &mut self,
        doc: &Document,
        kind: &LayerKind,
        visited: &mut Vec<Uuid>,
    ) -> bool {
        match kind {
            LayerKind::Footage { item, .. } => match doc.item(*item) {
                Some(ProjectItem::Footage(f)) => self.item_has_audio(*item, &footage_path(f)),
                _ => false,
            },
            LayerKind::Precomp { comp: nested_id } => {
                if visited.contains(nested_id) {
                    return false;
                }
                let Some(nested) = doc.comp(*nested_id) else {
                    return false;
                };
                visited.push(*nested_id);
                let mut has = false;
                for l in &nested.layers {
                    if self.kind_has_audio(doc, &l.kind, visited) {
                        has = true;
                        break;
                    }
                }

                if let Some(graph) = &nested.graph {
                    for node in &graph.nodes {
                        let lumit_core::comp_graph::GraphNode::Read { id, item, .. } = node else {
                            continue;
                        };
                        let read = doc
                            .item(*item)
                            .and_then(|i| lumit_core::comp_graph::read_layer(*id, i, nested));
                        if read.is_some_and(|l| self.kind_has_audio(doc, &l.kind, visited)) {
                            has = true;
                            break;
                        }
                    }
                }
                visited.pop();
                has
            }
            LayerKind::Sequence { clips } => {
                clips
                    .iter()
                    .filter(|clip| clip.audible)
                    .any(|clip| match clip.source {
                        ClipSource::Footage(item) => {
                            self.kind_has_audio(doc, &LayerKind::Footage { item }, visited)
                        }
                        ClipSource::Comp(comp) => {
                            self.kind_has_audio(doc, &LayerKind::Precomp { comp }, visited)
                        }
                        ClipSource::Solid(_) | ClipSource::Adjustment => false,
                    })
            }
            _ => false,
        }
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
