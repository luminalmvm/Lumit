use std::sync::Mutex;

use flutter_rust_bridge::frb;
use lumit_core::anim::SideInterp;

use crate::api::effect::BridgeSideInterp;

static SIDE: Mutex<SideInterp> = Mutex::new(SideInterp::Linear);

#[frb(sync)]
pub fn set_new_key_side(side: BridgeSideInterp) {
    if let Ok(mut held) = SIDE.lock() {
        *held = side.write();
    }
}

#[frb(ignore)]
pub(crate) fn side() -> SideInterp {
    SIDE.lock().map_or(SideInterp::Linear, |held| *held)
}
