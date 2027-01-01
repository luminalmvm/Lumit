//! A layer's Orient across the seam: the choice, and the turn it comes to at a
//! frame, so the Viewer's box sits where the picture has it. The motion path
//! it turns along is set here too.

use flutter_rust_bridge::frb;
use lumit_core::orient::{Orient, Turn};

use crate::api::{layer::LayerReference, BridgeError};

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeOrient {
    Off,
    AlongPath,
    TowardsCamera,
}

impl BridgeOrient {
    #[frb(ignore)]
    pub(crate) fn of(orient: Orient) -> Self {
        match orient {
            Orient::Off => Self::Off,
            Orient::AlongPath => Self::AlongPath,
            Orient::TowardsCamera => Self::TowardsCamera,
        }
    }

    #[frb(ignore)]
    fn core(self) -> Orient {
        match self {
            Self::Off => Orient::Off,
            Self::AlongPath => Orient::AlongPath,
            Self::TowardsCamera => Orient::TowardsCamera,
        }
    }
}

/// What Orient, and points followed without Position, add at one frame: degrees
/// on a flat layer, or nine numbers row by row, the turn outside a 3D layer's.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeOrientTurn {
    pub degrees: f64,
    pub rows: Option<Vec<f64>>,
    pub size: f64,
}

impl LayerReference {
    #[frb(sync)]
    pub fn set_orient(&self, orient: BridgeOrient) -> Result<(), BridgeError> {
        self.commit(lumit_core::ops::Op::SetLayerOrient {
            comp: self.comp_id,
            layer: self.layer_id,
            orient: orient.core(),
        })
    }

    /// Run Position along a smooth path through its keys, or straight from
    /// key to key.
    #[frb(sync)]
    pub fn set_curved_path(&self, curved: bool) -> Result<(), BridgeError> {
        use lumit_core::motion_path::MotionPath;
        self.commit(lumit_core::ops::Op::SetLayerMotionPath {
            comp: self.comp_id,
            layer: self.layer_id,
            path: if curved {
                MotionPath::Curved
            } else {
                MotionPath::Straight
            },
        })
    }

    /// The turn at comp frame `frame`, `None` where nothing adds one.
    #[frb(sync)]
    pub fn orient_turn_at(&self, frame: i64) -> Result<Option<BridgeOrientTurn>, BridgeError> {
        let doc = {
            let proj = self.project()?;
            let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            proj.store.snapshot()
        };
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidComp)?;
        let t = comp
            .frame_rate
            .time_of_frame(frame)
            .map_err(|_| BridgeError::InvalidTime)?
            .0
            .to_f64();
        let ride = lumit_render::build::attach::ride(&doc, (self.comp_id, self.layer_id), t);
        let (spin, size) = ride.map_or((0.0, 1.0), |r| (r.turn, r.size));
        let comp = &*lumit_core::group::retime::stilled(comp, t);
        let layer = comp
            .layers
            .iter()
            .find(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        if layer.transform.orient.is_off() && (spin, size) == (0.0, 1.0) {
            return Ok(None);
        }
        let context = lumit_core::model::comp_context(&doc, comp, t);
        let read = lumit_core::model::context_reader(&context, t);
        let solves = lumit_render::track::solves_for(&doc);
        let turn = lumit_core::orient::turn_at(comp, layer, t, &read, solves);
        let (sin, cos) = spin.to_radians().sin_cos();
        let spun = |[x, y, z]: [[f64; 3]; 3]| {
            let on = |a: f64, b: f64| [0, 1, 2].map(|i| a * x[i] + b * y[i]);
            [on(cos, -sin), on(sin, cos), z].concat()
        };
        let plain = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let (degrees, rows) = match turn {
            Some(Turn::Flat(degrees)) => (degrees + spin, None),
            Some(Turn::Rows(m)) => (0.0, Some(spun(m))),
            None if layer.is_3d() => (0.0, Some(spun(plain))),
            None => (spin, None),
        };
        Ok(Some(BridgeOrientTurn {
            degrees,
            rows,
            size,
        }))
    }
}
