use lumit_core::fx::phys::panel::PanelForce;

use super::Source;

pub(super) fn placed(src: &Source<'_>, lt: f64) -> Vec<PanelForce> {
    let tc = lt + src.layer.start_offset.0.to_f64();
    lumit_core::fx::effects::force::placed(src.doc, src.comp, src.layer, tc)
}
