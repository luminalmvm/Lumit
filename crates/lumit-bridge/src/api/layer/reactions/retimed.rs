use super::*;
use lumit_core::fx::registry::AudioTap;
use lumit_core::reactions::retime::Change;

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeRetimeChange {
    React {
        reaction: String,
        hearing: BridgeHearing,
    },
    Swap {
        reaction: String,
    },
    Tune {
        dial: BridgeDial,
        value: f64,
    },
    Bend {
        side: BridgeHitSide,
        curve: BridgeScalar,
    },
    Aim {
        at: Option<uuid::Uuid>,
    },
    Shape {
        band: BridgeBand,
        decay: f64,
    },
    Again,
}

#[frb(sync)]
#[must_use]
pub fn retime_subject() -> uuid::Uuid {
    retime::SUBJECT
}

impl LayerReference {
    #[frb(ignore)]
    fn retime_clip(&self) -> Result<Option<(Layer, Clip)>, BridgeError> {
        let row = self.item()?;
        let clip = match (&row.kind, self.graph_clip) {
            (lumit_core::model::LayerKind::Sequence { clips }, Some(id)) => {
                clips.iter().find(|c| c.id == id).cloned()
            }
            _ => None,
        };
        Ok(clip.map(|clip| (row, clip)))
    }

    #[frb(ignore)]
    pub(super) fn retime_recipe(&self) -> Result<Option<Recipe>, BridgeError> {
        Ok(match self.retime_clip()? {
            Some((_, clip)) => clip.retime.as_ref().and_then(Recipe::read),
            None => Recipe::of(&self.item()?),
        })
    }

    pub fn react_retime(
        &self,
        change: BridgeRetimeChange,
        linked: bool,
    ) -> Result<(), BridgeError> {
        let doc = self.document()?;
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidItem)?;
        let own = |l: &&Layer| l.id == self.layer_id;
        let layer = comp.layers.iter().find(own);
        let row = layer.ok_or(BridgeError::InvalidItem)?;
        let held = self.retime_clip()?.map(|(_, clip)| clip);
        let shown = match &held {
            Some(own) => clip::as_layer(row, own).ok_or(BridgeError::NotRetimeable)?,
            None => row.clone(),
        };
        let layer = &shown;
        if !retime::takes(layer) {
            return Err(BridgeError::NotRetimeable);
        }
        let named = |id: &str| Reaction::from_id(id).ok_or(BridgeError::UnknownEffectName);
        let mut rows = Vec::new();
        let bent;
        let change = match change {
            BridgeRetimeChange::React { reaction, hearing } => {
                Change::React(named(&reaction)?, hearing_of(hearing))
            }
            BridgeRetimeChange::Swap { reaction } => Change::Swap(named(&reaction)?),
            BridgeRetimeChange::Tune { dial, value } => Change::Tune(dial_of(dial), value),
            BridgeRetimeChange::Bend { side, curve } => {
                bent = curve.property_at(lumit_core::time::Rational::ZERO)?;
                Change::Bend(side_of(side), &bent)
            }
            BridgeRetimeChange::Aim { at } => Change::Aim(at),
            BridgeRetimeChange::Shape { band, decay } => {
                rows.extend(band_rows(&band));
                rows.push(("decay", decay));
                Change::Shape(&rows)
            }
            BridgeRetimeChange::Again => Change::Again,
        };
        let bad = |_| BridgeError::InvalidItem;
        let recipe = Recipe::changed(layer, comp, change).map_err(bad)?;
        let heard = recipe.unheard(&doc, self.comp_id, self.layer_id);
        let scene = heard.comp(self.comp_id).ok_or(BridgeError::InvalidItem)?;
        let tap = lumit_render::audio_tap::DocumentAudio::new(&heard, scene, 0.0);
        let node = recipe.band().and_then(|id| recipe.graph.node(id));
        let node = node.ok_or(BridgeError::InvalidItem)?;
        let whole = source_of(node) == lumit_core::fx::drivers::audio_level::SOURCE_THIS_COMP;
        let hears = node.layer_ref("audio").filter(|_| !whole);
        if (!whole && hears.is_none()) || tap.heard(hears, None).is_none() {
            return Err(BridgeError::NoAudio);
        }
        let map = recipe
            .bake(
                &heard,
                scene.frame_rate,
                self.comp_id,
                layer,
                &tap as &dyn AudioTap,
            )
            .ok_or(BridgeError::InvalidTime)?;
        if let Some(held) = held {
            return self.write_clip(&held, linked, |next| {
                clip::put(next, map).map_err(|_| BridgeError::InvalidTime)
            });
        }
        let now = self.item()?;
        let same = now.retime == layer.retime
            && now.in_point == layer.in_point
            && now.out_point == layer.out_point
            && now.start_offset == layer.start_offset;
        if !same {
            return Err(BridgeError::InvalidItem);
        }
        self.commit(Op::SetRetimeProperty {
            comp: self.comp_id,
            layer: self.layer_id,
            retime: Some(map),
        })
    }

    #[frb(sync)]
    pub fn remove_retime_reaction(&self, linked: bool) -> Result<(), BridgeError> {
        if let Some((_, held)) = self.retime_clip()? {
            let before = clip::undo(&held).ok_or(BridgeError::InvalidItem)?;
            return self.write_clip(&held, linked, |next| {
                *next = before;
                Ok(())
            });
        }
        let layer = self.item()?;
        let recipe = Recipe::of(&layer).ok_or(BridgeError::InvalidItem)?;
        if recipe.was.is_none() {
            let off = self.toggle_op(&layer, false)?;
            return self.commit(off);
        }
        self.commit(Op::SetRetimeProperty {
            comp: self.comp_id,
            layer: self.layer_id,
            retime: recipe.was,
        })
    }

    #[frb(ignore)]
    fn write_clip(
        &self,
        held: &Clip,
        linked: bool,
        change: impl FnOnce(&mut Clip) -> Result<(), BridgeError>,
    ) -> Result<(), BridgeError> {
        let comp =
            crate::api::composition::CompositionReference::new(self.project_id, self.comp_id);
        comp.retime_clip(held, linked, change)
    }
}
