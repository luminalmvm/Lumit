use crate::api::composition::BridgeCompClock;
use crate::api::state::BridgeRenderedFrame;
use crate::export::driving::finished;
use flutter_rust_bridge::frb;

#[frb(non_opaque)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BridgeExportFacts {
    pub width: u32,
    pub frames: u32,
    pub ended: u32,
    pub edited: bool,
    pub missing: bool,
    pub earlier: bool,
    pub kept: bool,
    #[frb(default = false)]
    pub elsewhere: bool,
    pub clock: Option<BridgeCompClock>,
}

pub(crate) fn facts(row: &crate::export::QueueRow) -> BridgeExportFacts {
    BridgeExportFacts {
        width: row.facts.width,
        frames: row.facts.frames as u32,
        ended: row.facts.ended as u32,
        edited: row.facts.edited,
        missing: row.facts.missing,
        earlier: row.facts.earlier,
        kept: row.kept,
        clock: row.clock,
        elsewhere: !row.facts.project.is_nil() && !crate::closing::is_open(row.facts.project),
    }
}

pub fn export_queue_files(id: u32) -> Vec<String> {
    finished::files(id)
}

pub fn export_queue_picture(id: u32, max_edge: u32) -> Option<BridgeRenderedFrame> {
    finished::picture(id, max_edge).map(|(rgba, width, height)| BridgeRenderedFrame {
        frame: 0,
        width,
        height,
        rgba,
    })
}
