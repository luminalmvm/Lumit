use lumit_core::model::{Layer, LayerKind};
use std::collections::BTreeMap;
use uuid::Uuid;

pub(super) fn renew_clips(copy: &mut Layer) {
    if let LayerKind::Sequence { clips } = &mut copy.kind {
        let mut links = BTreeMap::new();
        let mut groups = BTreeMap::new();
        for clip in clips {
            let mut next = clip.duplicate();
            next.link = clip
                .link
                .map(|id| *links.entry(id).or_insert_with(Uuid::now_v7));
            next.group = clip
                .group
                .map(|id| *groups.entry(id).or_insert_with(Uuid::now_v7));
            *clip = next;
        }
    }
}
