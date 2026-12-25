//! The built-in presets an effect's menu offers ([`lumit_core::fx::presets`]).

use flutter_rust_bridge::frb;

use lumit_core::model::{EffectInstance, EffectValue, LayerKind};
use lumit_core::preset_parts::PresetParts;
use uuid::Uuid;

use crate::api::{
    effect::{
        BridgeColour, BridgeEffectInstance, BridgeEffectValue, BridgeParamValue, BridgePresetInfo,
        BridgeScalar,
    },
    layer::{InstanceHome, LayerReference},
    BridgeError,
};

impl BridgeEffectInstance {
    /// The names of the presets this effect ships with, in menu order. Engine
    /// labels, so the panel translates them. Empty for most effects.
    #[frb(sync)]
    pub fn preset_names(&self) -> Vec<String> {
        lumit_core::fx::presets::presets(&self.effect)
            .iter()
            .map(|p| p.name.to_owned())
            .collect()
    }
}

/// The saved presets that hold one effect of the kind `name` and nothing
/// else, in the library's order: what that effect's own menu can apply.
#[frb(sync)]
pub fn list_presets_for(name: String) -> Vec<BridgePresetInfo> {
    let only = |path: &str| {
        let text = std::fs::read_to_string(path).ok()?;
        if !text.contains(name.as_str()) {
            return Some(false);
        }
        let preset = lumit_core::preset::from_json(&text).ok()?;
        let kind =
            preset.wiring.is_none() && preset.effects.iter().all(|e| e.effect.match_name == name);
        Some(
            kind && (preset.effects.len() == 1
                || lumit_core::fx::effects::particulate::systems::one_effect(&preset.effects)),
        )
    };
    crate::api::effect::list_presets()
        .into_iter()
        .filter(|p| !p.keyed && only(&p.path) == Some(true))
        .collect()
}

impl LayerReference {
    /// Set `effect` to the settings a saved preset of its kind holds, as one
    /// undo step. Its name, its id and whether it is on stay; any keyframes
    /// start at comp frame `at_frame`, the playhead.
    #[frb(sync)]
    pub fn apply_saved_preset(
        &self,
        effect: &BridgeEffectInstance,
        text: String,
        at_frame: i64,
    ) -> Result<(), BridgeError> {
        let id = effect.id();
        let preset =
            lumit_core::preset::from_json(&text).map_err(|_| BridgeError::InvalidPreset)?;
        let kind = &effect.effect.effect.match_name;
        let mut systems: Vec<_> = (lumit_core::preset::instantiated(&preset).into_iter())
            .filter(|e| &e.effect.match_name == kind)
            .collect();
        self.migrate_in(&mut systems, &|_, _| false)?;
        let comp = self.composition()?;
        let layer = self.item()?;
        let own = lumit_text::seed::seed_size(&*self.document()?, &comp, &layer);
        lumit_core::fx::particle_presets::fit(&text, &mut systems, (comp.width, comp.height), own);
        let home = self.instance_home(&effect.effect)?;
        let at = self.own_time(&home, at_frame)?;
        let first = lumit_core::preset::first_key_time(&systems);
        let delta = at
            .checked_sub(first.unwrap_or(lumit_core::time::Rational::ZERO))
            .map_err(|_| BridgeError::InvalidTime)?;
        lumit_core::preset::shift_keys(&mut systems, delta);
        lumit_core::fx::particle_presets::start_at(&mut systems, delta.to_f64());
        lumit_core::scene_layer::suit(&layer, &mut systems, false);
        if lumit_core::fx::effects::particulate::systems::one_effect(&systems) {
            return self.with_instances(home, move |effects| {
                lumit_core::fx::effects::particulate::systems::replace(effects, id, systems)
                    .then_some(())
                    .ok_or(BridgeError::InvalidEffect)
            });
        }
        let mut chosen = systems
            .into_iter()
            .next()
            .ok_or(BridgeError::InvalidPreset)?;
        let doc = self.document()?;
        let gone = lumit_core::fx::effects::node_graph::comp_of(&chosen)
            .is_some_and(|comp| doc.comp(comp).is_none());
        self.with_instances(home, move |effects| {
            let instance = effects
                .iter_mut()
                .find(|e| e.id == id)
                .ok_or(BridgeError::InvalidEffect)?;
            if gone {
                let key = lumit_core::fx::effects::node_graph::EXTRA_KEY;
                chosen.extra.remove(key);
                chosen.extra.extend(instance.extra.remove_entry(key));
            }
            instance.params = chosen.params;
            instance.linked_pairs = chosen.linked_pairs;
            instance.plugin_state = chosen.plugin_state;
            instance.sample_temporally = chosen.sample_temporally;
            instance.roto = chosen.roto;
            lumit_core::fx::effects::particulate::rows::take_extra(instance, chosen.extra);
            Ok(())
        })
    }

    #[frb(ignore)]
    pub(crate) fn own_time(
        &self,
        home: &InstanceHome,
        at_frame: i64,
    ) -> Result<lumit_core::time::Rational, BridgeError> {
        let start = match home {
            InstanceHome::Clip(clip) => {
                let (clips, index) = self.clips_and_index(*clip)?;
                clips[index].place_start
            }
            _ => lumit_core::time::Rational::ZERO,
        };
        let zero = match home {
            InstanceHome::Group(_) => lumit_core::time::Rational::ZERO,
            _ => self.item()?.start_offset.0,
        };
        let comp = self.composition()?;
        let at_frame = match home {
            InstanceHome::Group(_) => at_frame,
            _ => lumit_core::group::retime::shown_frame(&comp, self.layer_id, at_frame),
        };
        comp.frame_rate
            .time_of_frame(at_frame.max(0))
            .and_then(|at| at.0.checked_sub(zero)?.checked_sub(start))
            .map_err(|_| BridgeError::InvalidTime)
    }

    /// Set `effect` to the `preset`-th of its built-in presets, as one undo
    /// step. Any keyframes start at comp frame `at_frame`, the playhead.
    #[frb(sync)]
    pub fn apply_effect_preset(
        &self,
        effect: &BridgeEffectInstance,
        preset: u32,
        at_frame: i64,
    ) -> Result<(), BridgeError> {
        let id = effect.id();
        let chosen = lumit_core::fx::presets::presets(&effect.effect)
            .get(preset as usize)
            .copied()
            .ok_or(BridgeError::InvalidEffect)?;
        let layer = self.item()?;
        let raster = self.stack_raster(id)?;
        // A 3D model's material starts from its file's own values.
        let file = lumit_render::model_material::file_rows(&*self.document()?, &layer, id);
        let home = self.instance_home(&effect.effect)?;
        let at = self.own_time(&home, at_frame)?;
        self.with_instances(home, move |effects| {
            let instance = effects
                .iter_mut()
                .find(|e| e.id == id)
                .ok_or(BridgeError::InvalidEffect)?;
            match &file {
                Some(file) => lumit_core::fx::presets::apply_over(instance, &chosen, at, file),
                None => lumit_core::fx::presets::apply(instance, &chosen, at, raster),
            }
            Ok(())
        })
    }

    #[frb(ignore)]
    fn stack_raster(&self, effect: Uuid) -> Result<(f64, f64), BridgeError> {
        let holds = |effects: &[EffectInstance]| effects.iter().any(|e| e.id == effect);
        let comp = self.composition()?;
        let layer = self.item()?;
        if let LayerKind::Sequence { clips } = &layer.kind {
            if let Some(clip) = clips.iter().find(|c| holds(&c.effects)) {
                return self.clip_picture_size(clip.id);
            }
        }
        if comp.groups.iter().any(|g| holds(&g.effects)) {
            return Ok((f64::from(comp.width), f64::from(comp.height)));
        }
        let (w, h) = lumit_text::seed::seed_size(&*self.document()?, &comp, &layer);
        Ok((f64::from(w), f64::from(h)))
    }

    /// The rows a new effect like `effect` starts somewhere other than its
    /// schema says: the points it centres on the picture its stack runs on,
    /// as a Transform's anchor and position. Reset puts them back there.
    #[frb(sync)]
    pub fn seeded_defaults(&self, effect: Uuid) -> Result<Vec<BridgeParamValue>, BridgeError> {
        let layer = self.item()?;
        let comp = self.composition()?;
        let clips = match &layer.kind {
            LayerKind::Sequence { clips } => clips.as_slice(),
            _ => &[],
        };
        let Some(name) = (layer.effects.iter())
            .chain(clips.iter().flat_map(|c| &c.effects))
            .chain(comp.groups.iter().flat_map(|g| &g.effects))
            .find(|e| e.id == effect)
            .map(|e| e.effect.match_name.clone())
        else {
            return Ok(Vec::new());
        };
        let (w, h) = self.stack_raster(effect)?;
        let plain = lumit_core::fx::builtins::instantiate(&name);
        let seeded = lumit_core::fx::builtins::instantiate_for_raster(&name, w, h);
        let (Some(plain), Some(seeded)) = (plain, seeded) else {
            return Ok(Vec::new());
        };
        let fixed = |e: &EffectInstance, id: &str| {
            let held = |prop: &lumit_core::anim::Property| match prop.animation {
                lumit_core::anim::Animation::Static(v) => Some(v),
                _ => None,
            };
            match &e.params.iter().find(|p| p.id == id)?.value {
                EffectValue::Float(prop) => held(prop).map(|v| vec![v]),
                EffectValue::Colour(channels) => channels.iter().map(held).collect(),
                _ => None,
            }
        };
        Ok((seeded.params.iter())
            .filter_map(|p| {
                let v =
                    fixed(&seeded, &p.id).filter(|v| fixed(&plain, &p.id).as_ref() != Some(v))?;
                let value = match v[..] {
                    [r, g, b, a] => BridgeEffectValue::Colour(BridgeColour {
                        r: BridgeScalar::Static(r),
                        g: BridgeScalar::Static(g),
                        b: BridgeScalar::Static(b),
                        a: BridgeScalar::Static(a),
                    }),
                    _ => BridgeEffectValue::Float(BridgeScalar::Static(v[0])),
                };
                Some(BridgeParamValue {
                    id: p.id.clone(),
                    value,
                })
            })
            .collect())
    }

    /// A `.lumfx` document of the chosen parts of this layer: the effects named
    /// by `effects` with the drivers that feed them, its transform keys, and its
    /// text animators. An empty `effects` takes no effects. Named `name`, and
    /// handed back as text, as [`Self::save_preset`] hands it back.
    #[frb(sync)]
    pub fn save_preset_parts(
        &self,
        name: String,
        effects: Vec<Uuid>,
        transform_keys: bool,
        text_animators: bool,
    ) -> Result<String, BridgeError> {
        let layer = self.leaving()?;
        let effects =
            lumit_core::fx::effects::particulate::systems::with_members(&layer.effects, &effects);
        let mut taken: Vec<_> = layer
            .effects
            .iter()
            .filter(|e| effects.contains(&e.id))
            .cloned()
            .collect();
        lumit_core::fx::effects::particulate::systems::detach(&mut taken);
        let wiring = lumit_core::preset::wiring_of(&layer.graph, &layer.effects, &effects);
        let text = lumit_core::preset::to_json_wired(&name, &taken, wiring)
            .map_err(|_| BridgeError::InvalidPreset)?;
        let parts = PresetParts {
            transform: if transform_keys {
                lumit_core::preset_parts::keyed_rows(&layer.transform)
            } else {
                Vec::new()
            },
            animators: match &layer.kind {
                LayerKind::Text { document } if text_animators => document.animators.clone(),
                _ => Vec::new(),
            },
        };
        parts
            .written_into(&text)
            .map_err(|_| BridgeError::InvalidPreset)
    }

    /// Lay a copied stack or a preset onto this layer, **timed to the playhead**:
    /// whatever its earliest keyframe was, it lands at `at_frame` and the rest
    /// keep their spacing, across the effects, the transform keys and the text
    /// animators alike.
    ///
    /// An effect copied from a layer that flashes at 4 s and pasted while the
    /// playhead sits at 12 s flashes at 12 s, not off the end of the comp.
    /// Nothing keyed has no timing to place. Each effect arrives with a fresh
    /// instance id. A list the layer can't take is left out: text animators off
    /// a text layer, transform keys on a layer with no picture.
    ///
    /// `at_frame` is a **comp** frame; the shift is worked out in the target
    /// layer's own local time, so a layer that starts later does not
    /// double-count its offset. One commit, so one undo.
    #[frb(sync)]
    pub fn paste_effects(&self, text: String, at_frame: i64) -> Result<(), BridgeError> {
        use lumit_core::ops::Op;

        let preset =
            lumit_core::preset::from_json(&text).map_err(|_| BridgeError::InvalidPreset)?;
        let mut parts = PresetParts::from_json(&text);

        // Comp frame -> the layer's own clock, the space keyframes live in.
        let comp = self.composition()?;
        let layer = self.item()?;
        if layer.audio_only {
            parts.transform.clear();
        }
        if !matches!(layer.kind, LayerKind::Text { .. }) {
            parts.animators.clear();
        }
        let at_comp = comp
            .frame_rate
            .time_of_frame(lumit_core::group::retime::shown_frame(&comp, layer.id, at_frame).max(0))
            .map_err(|_| BridgeError::InvalidTime)?;
        let at_local = at_comp
            .delta(layer.start_offset)
            .map_err(|_| BridgeError::InvalidTime)?;

        // Copied with their wiring, the effects come back with their drivers and
        // wires, every id fresh, set down to the right of what the graph holds.
        let mut wired = preset.wiring.as_ref().map(|wiring| {
            let right = layer
                .graph
                .layout
                .iter()
                .map(|(_, xy)| xy[0])
                .fold(f64::MIN, f64::max);
            let at = if right == f64::MIN {
                [0.0, 0.0]
            } else {
                [right + 240.0, 0.0]
            };
            lumit_core::preset::group_instantiated(wiring, at)
        });
        let mut fresh: Vec<EffectInstance> = if wired.is_some() {
            Vec::new()
        } else {
            lumit_core::preset::instantiated(&preset)
        };
        let size = (comp.width, comp.height);
        let own = lumit_text::seed::seed_size(&*self.document()?, &comp, &layer);
        lumit_core::fx::particle_presets::fit(&text, &mut fresh, size, own);
        if let Some(wired) = &mut wired {
            lumit_core::fx::particle_presets::fit(&text, &mut wired.effects, size, own);
        }

        // One amount moves everything, so the lists keep their timing together.
        let first = [
            lumit_core::preset::first_key_time(&fresh),
            wired
                .as_ref()
                .and_then(|w| lumit_core::preset::first_key_time(&w.effects)),
            wired
                .as_ref()
                .and_then(|w| lumit_core::preset::first_key_time(&w.nodes)),
            parts.first_key_time(),
        ]
        .into_iter()
        .flatten()
        .min();
        if let Some(first) = first {
            let delta = at_local
                .0
                .checked_sub(first)
                .map_err(|_| BridgeError::InvalidTime)?;
            lumit_core::preset::shift_keys(&mut fresh, delta);
            if let Some(wired) = &mut wired {
                lumit_core::preset::shift_keys(&mut wired.effects, delta);
                lumit_core::preset::shift_keys(&mut wired.nodes, delta);
            }
            parts.shift_keys(delta);
        }
        let since = at_local
            .0
            .checked_sub(first.unwrap_or(lumit_core::time::Rational::ZERO))
            .map_err(|_| BridgeError::InvalidTime)?;
        lumit_core::fx::particle_presets::start_at(&mut fresh, since.to_f64());
        lumit_core::scene_layer::suit(&layer, &mut fresh, true);
        lumit_core::fx::effects::particulate::systems::name_copies(&layer.effects, &mut fresh);
        if let Some(wired) = &mut wired {
            lumit_core::fx::effects::particulate::systems::name_copies(
                &layer.effects,
                &mut wired.effects,
            );
        }

        let mut ops = Vec::new();
        if let Some(mut added) = wired {
            let mut graph = layer.graph.clone();
            graph.nodes.extend(added.nodes);
            graph.edges.extend(added.edges);
            graph.layout.extend(added.layout);
            graph.ties.extend(added.ties);
            self.migrate_in(
                &mut added.effects,
                &lumit_core::fx::builtins::wired_in(&graph),
            )?;
            ops.extend(lumit_core::fx::particle_presets::blur_on(
                &text,
                &comp,
                &layer,
                &added.effects,
            ));
            let mut effects = layer.effects.clone();
            effects.extend(added.effects);
            lumit_core::fx::effects::particulate::converted::prune(&mut graph, &mut effects);
            ops.push(lumit_core::fx::effects::particulate::rows::set_effects(
                self.comp_id,
                &layer,
                effects,
            ));
            ops.push(Op::SetLayerGraph {
                comp: self.comp_id,
                layer: self.layer_id,
                graph: Box::new(graph),
            });
        } else if !fresh.is_empty() {
            self.migrate_in(&mut fresh, &|_, _| false)?;
            ops.extend(lumit_core::fx::particle_presets::blur_on(
                &text, &comp, &layer, &fresh,
            ));
            let mut effects = layer.effects.clone();
            effects.extend(fresh);
            let doc = self.document()?;
            ops.push(lumit_core::fx::effects::depth_points::set_effects(
                &doc, &comp, &layer, effects,
            ));
        }
        let keyed: Vec<_> = parts.transform.iter().map(|row| row.prop).collect();
        for row in parts.transform {
            ops.push(Op::SetTransformProperty {
                comp: self.comp_id,
                layer: self.layer_id,
                prop: row.prop,
                animation: row.animation,
            });
        }
        if !parts.animators.is_empty() {
            if let LayerKind::Text { document: before } = &layer.kind {
                let mut document = before.clone();
                document.animators.extend(parts.animators);
                // The first animators grow the box the words are drawn in, so
                // the anchor moves with them and the words stay put, as
                // `set_text` does. An axis the preset keys keeps its keys.
                let shift = lumit_text::restyle::shift(before, &document);
                let free = |prop, by| if keyed.contains(&prop) { 0.0 } else { by };
                let shift = (
                    free(lumit_core::model::TransformProp::AnchorX, shift.0),
                    free(lumit_core::model::TransformProp::AnchorY, shift.1),
                );
                ops.push(Op::SetTextDocument {
                    comp: self.comp_id,
                    layer: self.layer_id,
                    document,
                    graph: None,
                });
                for (layer, prop, p) in lumit_text::restyle::moves(&comp, self.layer_id, shift) {
                    ops.push(Op::SetTransformProperty {
                        comp: self.comp_id,
                        layer,
                        prop,
                        animation: p.animation,
                    });
                }
            }
        }
        if ops.is_empty() {
            return Ok(());
        }
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(Op::Batch { ops })
            .map_err(BridgeError::OpError)?;
        Ok(())
    }
}
