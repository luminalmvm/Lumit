use std::sync::Arc;

use flutter_rust_bridge::frb;
use lumit_core::fx::effects::film_strip::{self, ways};
use lumit_core::model::Document;
use lumit_core::ops::Op;
use lumit_render::film_shape::FilmShape;
use uuid::Uuid;

use crate::api::layer::{shown_moment, InstanceHome, LayerReference};
use crate::api::BridgeError;

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeNewPath {
    Wave,
    FlyThrough,
    Coil,
    Loop,
    LoopTheLoop,
}

impl BridgeNewPath {
    #[frb(ignore)]
    fn core(self) -> ways::NewPath {
        match self {
            Self::Wave => ways::NewPath::Wave,
            Self::FlyThrough => ways::NewPath::FlyThrough,
            Self::Coil => ways::NewPath::Coil,
            Self::Loop => ways::NewPath::Loop,
            Self::LoopTheLoop => ways::NewPath::LoopTheLoop,
        }
    }
}

impl LayerReference {
    #[frb(sync)]
    pub fn lay_film(&self, strip: Uuid, path: BridgeNewPath) -> Result<(), BridgeError> {
        let path = path.core();
        let comp = self.composition()?;
        let ways = ways::lay(&self.document()?, &comp, &self.item()?, path);
        self.film_laid(strip, Some(path), ways)
    }

    #[frb(sync)]
    pub fn lay_drawn_film(&self, strip: Uuid, points: Vec<f64>) -> Result<(), BridgeError> {
        let points: Vec<[f64; 3]> = points.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect();
        let comp = self.composition()?;
        let ways = ways::drawn(&comp, &self.item()?, &points);
        self.film_laid(strip, None, ways)
    }

    #[frb(ignore)]
    pub(crate) fn film_shape(&self, doc: &Arc<Document>, at_frame: i64) -> Option<FilmShape> {
        let comp = doc.comp(self.comp_id)?;
        let t = shown_moment(comp, self.layer_id, at_frame.max(0)).ok()?;
        FilmShape::of(doc, comp, self.layer_id, t.0.to_f64())
    }

    #[frb(ignore)]
    fn film_laid(
        &self,
        strip: Uuid,
        path: Option<ways::NewPath>,
        laid: Option<Vec<Op>>,
    ) -> Result<(), BridgeError> {
        let mut laid = laid.ok_or(BridgeError::InvalidTime)?;
        let (doc, comp) = (self.document()?, self.composition()?);
        let change = self.stack_op(&doc, InstanceHome::Effects, |list| {
            let film = list
                .iter_mut()
                .find(|e| e.id == strip && e.effect.match_name == film_strip::MATCH_NAME)
                .ok_or(BridgeError::StaleEffectStack)?;
            ways::follow(film, &comp, path);
            Ok(())
        })?;
        laid.extend(change.map(|(op, _)| op));
        self.commit_stack(&doc, Op::Batch { ops: laid })
    }
}
