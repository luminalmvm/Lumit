use super::CompositionReference;
use crate::api::effect::BridgeScalar;
use crate::api::layer::{BridgeLayerSwitch, LayerReference};
use crate::api::mixer::{BridgeAudioChannelLayout, BridgeAutomationMode, BridgeDuck};
use crate::api::retime::BridgeRetimeInterp;
use crate::api::BridgeError;
use flutter_rust_bridge::frb;
use lumit_core::edits::layers::{self, RouteEdit, Selection};
use lumit_core::model::{Composition, Document, Layer};
use lumit_core::ops::{Op, OpError};
use uuid::Uuid;

#[frb(non_opaque)]
pub enum BridgeLayerEdit {
    Duplicate,
    ReplaceSource {
        item: crate::api::project_item::ItemReference,
    },
    Remove,
    Paste {
        documents: Vec<String>,
        at_frame: Option<i64>,
    },
    NewBus {
        row: Option<u32>,
    },
    Effect {
        name: String,
    },
    Label {
        value: u8,
    },
    Switch {
        which: BridgeLayerSwitch,
        enabled: bool,
    },
    Channels {
        layout: BridgeAudioChannelLayout,
    },
    Automation {
        mode: BridgeAutomationMode,
    },
    SoloSafe {
        enabled: bool,
    },
    Gain {
        db: f64,
    },
    ResetLevel {
        pan: bool,
        frame: i64,
    },
    Duck {
        value: Option<BridgeDuck>,
    },
    Output {
        bus: Option<Uuid>,
    },
    Send {
        bus: Uuid,
        enabled: bool,
    },
    MuteSend {
        bus: Uuid,
        muted: bool,
    },
    Retime {
        enabled: bool,
    },
    RetimeMaps {
        maps: Vec<(Uuid, BridgeScalar)>,
    },
    Stretch {
        speed_percent: f64,
    },
    Freeze {
        frame: i64,
        hold_frames: i64,
    },
    Interpolation {
        value: BridgeRetimeInterp,
    },
}

#[frb(non_opaque)]
pub enum BridgeEditFailure {
    Stale,
    Locked,
    Route,
    Invalid,
    Source,
    NestingLoop,
}

impl BridgeError {
    #[frb(sync)]
    pub fn edit_failure(&self) -> BridgeEditFailure {
        match self {
            Self::StaleEdit | Self::StaleEffectStack | Self::OpError(OpError::UnknownLayer) => {
                BridgeEditFailure::Stale
            }
            Self::NotConvertible => BridgeEditFailure::Source,
            Self::OpError(OpError::NestingLoop) => BridgeEditFailure::NestingLoop,
            Self::OpError(OpError::LayerLocked) => BridgeEditFailure::Locked,
            Self::OpError(OpError::InvalidRoute(_)) => BridgeEditFailure::Route,
            _ => BridgeEditFailure::Invalid,
        }
    }
}

struct Plan<'a> {
    target: CompositionReference,
    doc: &'a Document,
    comp: &'a Composition,
    ops: Vec<Op>,
    created: Vec<LayerReference>,
}

#[derive(serde::Deserialize)]
struct Copied {
    comp: Uuid,
    #[serde(default)]
    layer: Option<Layer>,
    #[serde(default)]
    layers: Vec<Layer>,
    #[serde(default)]
    with: Option<lumit_project::bring::Excerpt>,
}

impl Plan<'_> {
    fn insert(&mut self, layer: Layer, index: usize) {
        self.created.push(LayerReference::new(
            self.target.project_id(),
            self.comp.id,
            layer.id,
        ));
        self.ops.push(Op::AddLayer {
            comp: self.comp.id,
            index,
            layer: Box::new(layer),
        });
    }

    fn paste(&mut self, documents: &[String], at_frame: Option<i64>) -> Result<(), BridgeError> {
        let mut copied: Vec<Copied> = documents
            .iter()
            .map(|text| serde_json::from_str(text).map_err(|_| BridgeError::InvalidItem))
            .collect::<Result<_, _>>()?;
        let source = copied.first().ok_or(BridgeError::InvalidItem)?.comp;
        if copied.iter().any(|item| item.comp != source) {
            return Err(BridgeError::InvalidItem);
        }
        let with = copied.iter_mut().find_map(|c| c.with.take());
        let mut old: Vec<Layer> = copied
            .into_iter()
            .flat_map(|c| c.layer.into_iter().chain(c.layers))
            .collect();
        if let Some((from, name)) = with.map(lumit_project::bring::Excerpt::opened) {
            (old, self.ops) =
                crate::arrivals::layers(self.doc, &from, self.comp.clone(), old, &name)
                    .ok_or(BridgeError::InvalidItem)?;
        }
        let originals: Vec<_> = old.iter().collect();
        let at = at_frame
            .map(|frame| self.comp.frame_rate.time_of_frame(frame.max(0)))
            .transpose()
            .map_err(|_| BridgeError::InvalidTime)?;
        let mut layers = layers::copies(&originals, self.comp, source == self.comp.id, at)
            .map_err(BridgeError::OpError)?;
        for layer in &mut layers {
            crate::packing::read_here(self.doc, layer.stored_effects_mut());
        }
        lumit_render::passes::follow_copies(self.doc, &old, &mut layers);
        for (index, mut layer) in layers.into_iter().enumerate() {
            crate::edits::solo_on_arrival(&mut layer, self.comp.layers.iter());
            self.insert(layer, index);
        }
        Ok(())
    }

    fn apply(
        &mut self,
        selected: Selection<'_>,
        action: BridgeLayerEdit,
    ) -> Result<(), BridgeError> {
        use BridgeLayerEdit::*;
        let comp = self.comp.id;
        match action {
            Paste {
                documents,
                at_frame,
            } => self.paste(&documents, at_frame)?,
            ReplaceSource { item } => {
                self.ops = crate::api::layer_source::replacement(
                    &self.target,
                    self.doc,
                    &selected,
                    &item,
                )?;
            }
            Duplicate => {
                let originals: Vec<_> = selected.rows.iter().map(|(_, l)| *l).collect();
                let mut copies = layers::copies(&originals, self.comp, true, None)
                    .map_err(BridgeError::OpError)?;
                let old: Vec<Layer> = originals.into_iter().cloned().collect();
                lumit_render::passes::follow_copies(self.doc, &old, &mut copies);
                let mut placed = Vec::with_capacity(copies.len());
                for (offset, ((index, original), copy)) in
                    selected.rows.into_iter().zip(copies).enumerate()
                {
                    placed.push((original.id, copy.id));
                    self.insert(copy, index + offset);
                }
                if let Some(op) =
                    lumit_core::group::order::GroupOrder::copies_above(self.comp, &placed)
                        .map_err(BridgeError::OpError)?
                {
                    self.ops.push(op);
                }
            }
            Remove => self.ops = selected.removal(),
            RetimeMaps { maps } => {
                if maps.len() != selected.rows.len() {
                    return Err(BridgeError::InvalidLayer);
                }
                let maps: std::collections::BTreeMap<_, _> = maps.into_iter().collect();
                for (_, l) in selected.rows {
                    let value = maps.get(&l.id).ok_or(BridgeError::InvalidLayer)?;
                    let reference = LayerReference::new(self.target.project_id(), comp, l.id);
                    self.ops.push(reference.map_op(l, value)?);
                }
            }
            NewBus { row } => {
                let bus = crate::api::routes::bus_layer(self.comp);
                let output = RouteEdit::Output(Some(bus.id));
                self.insert(bus, super::insert_row(row, self.comp.layers.len()));
                for (_, l) in selected.rows {
                    if !l.is_bus() {
                        self.ops.extend(output.operation(comp, l));
                    }
                }
            }
            action => {
                for (_, l) in selected.rows {
                    if let Some(op) = self.operation(l, &action)? {
                        self.ops.push(op);
                    }
                }
            }
        }
        Ok(())
    }

    fn operation(&self, l: &Layer, action: &BridgeLayerEdit) -> Result<Option<Op>, BridgeError> {
        use BridgeLayerEdit::*;
        let comp = self.comp.id;
        let layer = l.id;
        let reference = LayerReference::new(self.target.project_id(), comp, layer);
        Ok(match *action {
            Effect { ref name } => Some(reference.add_effect_op(name, self.doc, self.comp, l)?),
            Retime { enabled } => (enabled != l.retime.is_some())
                .then(|| reference.toggle_op(l, enabled))
                .transpose()?,
            Interpolation { value } => (!crate::api::retime::all_set_to(l, value))
                .then(|| reference.interpolation_op(l, value)),
            Stretch { speed_percent } => {
                Some(reference.stretch_op(l, self.comp.frame_rate, speed_percent)?)
            }
            Freeze { frame, hold_frames } => {
                Some(reference.freeze_op(self.comp, l, frame, hold_frames)?)
            }
            Switch { which, enabled } => {
                if matches!(which, BridgeLayerSwitch::Adjustment) {
                    return Err(BridgeError::NotConvertible);
                }
                super::switches::layer_switch_op(comp, l, which, enabled)
            }
            Label { value } => (l.label != value).then_some(Op::SetLayerLabel {
                comp,
                layer,
                label: value,
            }),
            Channels { layout } => {
                if !(l.audio_only || l.is_bus()) {
                    return Err(BridgeError::InvalidLayer);
                }
                let layout = layout.read();
                (layout != l.audio_routes.layout).then_some(Op::SetLayerAudioLayout {
                    comp,
                    layer,
                    layout,
                })
            }
            Automation { mode } => {
                let mode = mode.read();
                (mode != l.automation).then_some(Op::SetLayerAutomation { comp, layer, mode })
            }
            SoloSafe { enabled } => {
                (l.switches.solo_safe != enabled).then_some(Op::SetLayerSoloSafe {
                    comp,
                    layer,
                    solo_safe: enabled,
                })
            }
            Gain { db } => {
                if !db.is_finite() {
                    return Err(BridgeError::InvalidTime);
                }
                let db = crate::api::mixer::gain_in_range(db);
                (l.audio_gain_db != db).then_some(Op::SetLayerAudioGain { comp, layer, db })
            }
            ResetLevel { pan, frame } => {
                layers::reset_level(self.comp, l, pan, frame).map_err(BridgeError::OpError)?
            }
            Duck { value } => {
                let duck = value.map(|d| d.read()).transpose()?;
                (duck != l.duck).then_some(Op::SetLayerDuck { comp, layer, duck })
            }
            Output { bus } => RouteEdit::Output(bus).operation(comp, l),
            Send { bus, enabled } => RouteEdit::Send { bus, enabled }.operation(comp, l),
            MuteSend { bus, muted } => RouteEdit::Mute { bus, muted }.operation(comp, l),
            ReplaceSource { .. }
            | Paste { .. }
            | Duplicate
            | Remove
            | NewBus { .. }
            | RetimeMaps { .. } => return Err(BridgeError::InvalidLayer),
        })
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn copy_layers(&self, layers: Vec<Uuid>) -> Result<String, BridgeError> {
        let first = *layers.first().ok_or(BridgeError::InvalidLayer)?;
        let doc = LayerReference::new(self.project_id(), self.id, first).leaving_document()?;
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let layers: Vec<&Layer> = (comp.layers.iter())
            .filter(|l| layers.contains(&l.id))
            .collect();
        let name = {
            let project = self.project()?;
            let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
            crate::arrivals::name(&state)
        };
        let with = lumit_project::bring::Excerpt::of(&doc, name, &layers)
            .map_err(|_| BridgeError::InvalidItem)?;
        serde_json::to_string(&serde_json::json!({
            "format": 1,
            "kind": "layers",
            "comp": self.id,
            "layers": layers,
            "with": with,
        }))
        .map_err(|_| BridgeError::InvalidItem)
    }

    #[frb(sync)]
    pub fn edit_layers(
        &self,
        layers: Vec<Uuid>,
        action: BridgeLayerEdit,
        revision: Option<u64>,
    ) -> Result<Vec<LayerReference>, BridgeError> {
        let project = self.project()?;
        let (doc, at) = project
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot_and_revision();
        if revision.is_some_and(|r| r != at) {
            return Err(BridgeError::StaleEdit);
        }
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let allow_locked = matches!(
            action,
            BridgeLayerEdit::Duplicate
                | BridgeLayerEdit::Label { .. }
                | BridgeLayerEdit::Switch {
                    which: BridgeLayerSwitch::Locked | BridgeLayerSwitch::Shy,
                    ..
                }
        );
        // A locked layer stays as it is, and the rest of the selection still takes the edit.
        let mut selected = Selection::resolve(comp, &layers).map_err(BridgeError::OpError)?;
        if !allow_locked && !selected.rows.is_empty() {
            selected.rows.retain(|(_, l)| !l.switches.locked);
            if selected.rows.is_empty() {
                return Err(BridgeError::OpError(OpError::LayerLocked));
            }
        }
        let mut plan = Plan {
            target: self.clone(),
            doc: &doc,
            comp,
            ops: Vec::new(),
            created: Vec::new(),
        };
        plan.apply(selected, action)?;
        if !plan.ops.is_empty() {
            let op = if plan.ops.len() == 1 {
                plan.ops.remove(0)
            } else {
                Op::Batch { ops: plan.ops }
            };
            let op = crate::freed::over(self.project, &doc, op)?;
            let current = project
                .write()
                .map_err(|_| BridgeError::WriteFailed)?
                .store
                .commit_if_current(&doc, op)
                .map_err(BridgeError::OpError)?;
            if !current {
                return Err(BridgeError::StaleEdit);
            }
        }
        Ok(plan.created)
    }
}

impl LayerReference {
    #[frb(ignore)]
    pub(crate) fn edit_layer(
        &self,
        action: BridgeLayerEdit,
    ) -> Result<Vec<LayerReference>, BridgeError> {
        CompositionReference::new(self.project_id, self.comp_id).edit_layers(
            vec![self.layer_id],
            action,
            None,
        )
    }
}

impl LayerReference {
    #[frb(ignore)]
    fn add_effect_op(
        &self,
        name: &str,
        doc: &Document,
        composition: &Composition,
        row: &Layer,
    ) -> Result<Op, BridgeError> {
        use lumit_core::fx;
        if fx::builtins::def(name)
            .is_some_and(|def| def.schema().category == fx::schema::FxCategory::Compositing)
            || name == lumit_core::comp_graph::NODE_GRAPH
            || name == fx::effects::template::MATCH_NAME
            || name == fx::effects::grade_group::GRADE_GROUP
        {
            return Err(BridgeError::NotAStackEffect);
        }
        let comp = composition.id;
        let layer = row.id;
        let (w, h) = lumit_text::seed::seed_size(doc, composition, row);
        let mut instance = fx::builtins::instantiate_for_raster(name, f64::from(w), f64::from(h))
            .ok_or(BridgeError::UnknownEffectName)?;
        Self::check_stack_additions(row, &[], std::slice::from_ref(&instance))?;
        fx::builtins::point_self_layer_params_at(&mut instance, layer);
        fx::builtins::spread_on_art(&mut instance, &row.kind);
        lumit_core::scene_layer::start_on(&row.kind, &mut instance);
        self.seed_extract_channels(None, &mut instance);
        let mut graph = row.graph.clone();
        if fx::catalogue::BUILTIN_DEFS
            .get(name)
            .is_some_and(|def| def.schema().category.is_driver())
        {
            graph.nodes.push(instance);
            return Ok(Op::SetLayerGraph {
                comp,
                layer,
                graph: Box::new(graph),
            });
        }
        let mut effects = row.effects.clone();
        let id = instance.id;
        effects.push(instance);
        crate::plugin_answers::settle(&row.effects, &mut effects);
        graph.wire_points_from_above(&effects, id);
        Ok(Op::Batch {
            ops: vec![
                fx::effects::film_strip::ways::set_effects(comp, row, effects),
                Op::SetLayerGraph {
                    comp,
                    layer,
                    graph: Box::new(graph),
                },
            ],
        })
    }
}
