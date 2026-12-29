use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalHits {
    #[layer(label = "Layer to hit")]
    pub physical_collide_with: bool,

    #[toggle(label = "All 3D layers", default = false)]
    pub physical_collide_all: bool,
}

pub const HIT_ALL: &str = "physical_collide_all";

pub const HIT_ROWS: &[&str] = &["physical_collide_with", HIT_ALL];
