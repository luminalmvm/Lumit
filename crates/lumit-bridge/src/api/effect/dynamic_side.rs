use flutter_rust_bridge::frb;
use lumit_core::anim::dynamic::{DynamicEase, DynamicKind, EaseDirection};

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeDynamicKind {
    Back,
    Bounce,
    Elastic,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeEaseDirection {
    In,
    Out,
    InOut,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeDynamicSide {
    pub kind: BridgeDynamicKind,
    pub direction: BridgeEaseDirection,
    pub amplitude: f64,
    pub period: f64,
    pub damping: f64,
}

impl BridgeDynamicSide {
    #[frb(ignore)]
    pub(crate) fn read(ease: DynamicEase) -> BridgeDynamicSide {
        BridgeDynamicSide {
            kind: match ease.kind {
                DynamicKind::Back => BridgeDynamicKind::Back,
                DynamicKind::Bounce => BridgeDynamicKind::Bounce,
                DynamicKind::Elastic => BridgeDynamicKind::Elastic,
            },
            direction: match ease.direction {
                EaseDirection::In => BridgeEaseDirection::In,
                EaseDirection::Out => BridgeEaseDirection::Out,
                EaseDirection::InOut => BridgeEaseDirection::InOut,
            },
            amplitude: ease.amplitude,
            period: ease.period,
            damping: ease.damping,
        }
    }

    #[frb(ignore)]
    pub(crate) fn write(self) -> DynamicEase {
        DynamicEase {
            kind: match self.kind {
                BridgeDynamicKind::Back => DynamicKind::Back,
                BridgeDynamicKind::Bounce => DynamicKind::Bounce,
                BridgeDynamicKind::Elastic => DynamicKind::Elastic,
            },
            direction: match self.direction {
                BridgeEaseDirection::In => EaseDirection::In,
                BridgeEaseDirection::Out => EaseDirection::Out,
                BridgeEaseDirection::InOut => EaseDirection::InOut,
            },
            amplitude: self.amplitude,
            period: self.period,
            damping: self.damping,
        }
    }
}
