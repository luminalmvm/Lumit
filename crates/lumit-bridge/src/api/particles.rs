use flutter_rust_bridge::frb;
use uuid::Uuid;

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeParticleCount {
    pub particles: u32,
    pub step_ms: f32,
}

#[frb(sync)]
#[must_use]
pub fn particle_count(effect: Uuid, frame: i64) -> Option<BridgeParticleCount> {
    lumit_render::sim::alive::of(effect, frame).map(|a| BridgeParticleCount {
        particles: a.particles,
        step_ms: a.step_ms,
    })
}
