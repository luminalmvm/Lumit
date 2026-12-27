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
    pub fn react_retime(&self, change: BridgeRetimeChange) -> Result<(), BridgeError> {
        if self.graph_clip.is_some() {
            return Err(BridgeError::NotRetimeable);
        }
        let doc = self.document()?;
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidItem)?;
        let own = |l: &&Layer| l.id == self.layer_id;
        let layer = comp.layers.iter().find(own);
        let layer = layer.ok_or(BridgeError::InvalidItem)?;
        if !retime::takes(layer) {
            return Err(BridgeError::NotRetimeable);
        }
        let named = |id: &str| Reaction::from_id(id).ok_or(BridgeError::UnknownEffectName);
        let mut rows = Vec::new();
        let change = match change {
            BridgeRetimeChange::React { reaction, hearing } => {
                Change::React(named(&reaction)?, hearing_of(hearing))
            }
            BridgeRetimeChange::Swap { reaction } => Change::Swap(named(&reaction)?),
            BridgeRetimeChange::Tune { dial, value } => Change::Tune(dial_of(dial), value),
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
    pub fn remove_retime_reaction(&self) -> Result<(), BridgeError> {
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
}
