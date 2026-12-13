use super::*;
use lumit_core::model::ProjectItem;

impl BridgeFileComp {
    #[frb(ignore)]
    pub(super) fn of(item: &ProjectItem) -> Option<Self> {
        let ProjectItem::Composition(comp) = item else {
            return None;
        };
        if lumit_core::sequence::ownership::is_artwork(comp) {
            return None;
        }
        Some(Self {
            id: comp.id,
            name: comp.name.clone(),
            width: comp.width,
            height: comp.height,
            fps_num: comp.frame_rate.num(),
            fps_den: comp.frame_rate.den(),
            duration_frames: comp
                .frame_rate
                .frame_at(lumit_core::time::CompTime(comp.duration.0)),
        })
    }
}
