//! Several footage items placed in a composition at once: what a drop of a
//! Project panel selection on the Timeline makes.

use flutter_rust_bridge::frb;
use lumit_core::anim::Property;
use lumit_core::model::{Layer, LayerKind};
use lumit_core::ops::Op;
use lumit_core::time::{CompTime, Duration, Rational};

use crate::api::footage::{BridgeSourceDrag, FootageReference};
use crate::api::project::ProjectReference;
use crate::api::{
    composition::{insert_row, CompositionReference},
    layer::LayerReference,
    project_item::ItemReference,
    streams::BridgeStreamsArrival,
    BridgeError,
};
use crate::frb_generated::RustOpaque;

/// What marks the Key light a first 3D model brought.
pub(crate) const AUTO_KEY: &str = "auto_key_light";

/// How long a still lasts in a run of dropped files, in seconds: what Cut's
/// drop gives one.
const STILL_SECONDS: i64 = 5;

#[derive(Default)]
#[frb(non_opaque)]
pub struct BridgeLayerPlacement {
    pub row: Option<u32>,
    pub start_frame: Option<i64>,
    pub position: Option<(f64, f64)>,
    pub arrival: Option<BridgeStreamsArrival>,
    pub light_names: Option<Vec<String>>,
    #[frb(default = false)]
    pub end_to_end: bool,
    #[frb(default = false)]
    pub audio_only: bool,
    pub source_drags: Option<Vec<BridgeSourceDrag>>,
}

impl CompositionReference {
    pub fn drop_sizes(
        &self,
        items: Vec<ItemReference>,
        paths: Vec<String>,
    ) -> Result<Vec<(f64, f64)>, BridgeError> {
        use lumit_core::model::ProjectItem;
        let project = self.project()?;
        let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = state.store.snapshot();
        let file = state.path.clone();
        drop(state);
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let frame = (comp.width as f32, comp.height as f32);
        let mut sizes = Vec::new();
        let filmed = (comp.layers.iter()).any(|l| matches!(l.kind, LayerKind::Camera { .. }));
        let mut footage = |item: &lumit_core::model::FootageItem, dropped: bool| {
            if lumit_scene::is_model(item.media.on_disk()) {
                let layer = crate::api::model::dropped_layer(comp, item);
                if let (LayerKind::Model { settings, .. }, false) = (&layer.kind, filmed) {
                    sizes.extend(
                        lumit_render::model::size_in_comp(item, settings, frame)
                            .map(|(w, h)| (f64::from(w), f64::from(h))),
                    );
                }
                return;
            }
            let source =
                crate::editorial_placement::sources::Source::footage(file.as_deref(), item);
            if source.picture() && (source.known() || !dropped) {
                let (_, w, h) = source.span_and_size(comp);
                sizes.push((w, h));
            }
        };
        let mut others = Vec::new();
        for item in items {
            match item {
                ItemReference::Footage(f) => {
                    if let Some(ProjectItem::Footage(item)) = doc.item(f.id()) {
                        footage(item, false);
                    }
                }
                ItemReference::Composition(c) => {
                    others.extend(doc.comp(c.id).map(|c| (c.width.into(), c.height.into())));
                }
                ItemReference::Solid(s) => {
                    others.extend(doc.solid(s.id).map(|s| (s.width.into(), s.height.into())));
                }
                _ => {}
            }
        }
        let mut listing = crate::listing::Listing::default();
        let mut runs = std::collections::HashSet::new();
        for path in paths {
            let Ok(item) = ProjectReference::footage_listed(&path, &mut listing) else {
                continue;
            };
            if item.sequence.is_none() || runs.insert(item.media.absolute_path.clone()) {
                footage(&item, true);
            }
        }
        sizes.extend(others);
        Ok(sizes)
    }

    #[frb(sync)]
    pub fn add_precomp_layer(
        &self,
        comp: &CompositionReference,
        row: Option<u32>,
        start_frame: Option<i64>,
    ) -> Result<LayerReference, BridgeError> {
        self.place_items(
            vec![ItemReference::Composition(comp.clone())],
            BridgeLayerPlacement {
                row,
                start_frame,
                ..Default::default()
            },
        )?
        .into_iter()
        .next()
        .ok_or(BridgeError::InvalidLayer)
    }

    #[frb(sync)]
    pub fn place_items(
        &self,
        items: Vec<ItemReference>,
        placement: BridgeLayerPlacement,
    ) -> Result<Vec<LayerReference>, BridgeError> {
        let BridgeLayerPlacement {
            row,
            start_frame,
            position,
            arrival,
            light_names,
            end_to_end,
            audio_only,
            source_drags,
        } = placement;
        if source_drags.as_ref().is_some_and(|drags| {
            drags.len() != items.len()
                || !items.iter().all(|i| matches!(i, ItemReference::Footage(_)))
        }) {
            return Err(BridgeError::InvalidItem);
        }
        if position.is_some_and(|(x, y)| !x.is_finite() || !y.is_finite()) {
            return Err(BridgeError::InvalidParam);
        }
        if items.iter().any(|item| item.project_id() != self.project) {
            return Err(BridgeError::InvalidItem);
        }
        let arrival = arrival.unwrap_or(BridgeStreamsArrival::First);
        let proj = self.project()?;
        let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = p.store.snapshot();
        let mut sources = crate::editorial_placement::sources::Sources::new(p.path.clone());
        drop(p);
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let index = insert_row(row, comp.layers.len());
        let dropped = comp
            .frame_rate
            .time_of_frame(start_frame.unwrap_or(0).max(0))
            .map_err(|_| BridgeError::InvalidTime)?;
        let origin = lumit_core::group::retime::arrival_time(comp, index, dropped).0;
        let mut start = origin;
        let five = Rational::new(STILL_SECONDS, 1).map_err(|_| BridgeError::InvalidTime)?;
        let still = comp
            .frame_rate
            .time_of_frame(comp.frame_rate.nearest_frame_at(CompTime(five)))
            .map_err(|_| BridgeError::InvalidTime)?
            .0;
        let footage = items
            .iter()
            .filter(|item| matches!(item, ItemReference::Footage(_)))
            .count();
        let mut layers = Vec::<Layer>::with_capacity(items.len());
        for (i, item) in items.into_iter().enumerate() {
            match item {
                ItemReference::Footage(item) => {
                    let (layer, beside) = Self::footage_layers_for_drop(
                        &mut sources,
                        &doc,
                        comp,
                        item.id(),
                        audio_only,
                        arrival,
                        source_drags.as_ref().and_then(|d| d.get(i)).copied(),
                    )?;
                    let fills = matches!(&layer.kind, LayerKind::Model { .. })
                        || (!layer.audio_only
                            && !sources
                                .get(&doc, lumit_core::sequence::ClipSource::Footage(item.id()))
                                .runs());
                    let by = if end_to_end { start } else { origin };
                    let length = if fills
                        && (end_to_end && footage > 1
                            || by >= comp.duration.0
                            || comp.automatic_duration())
                    {
                        still
                    } else if fills {
                        comp.duration
                            .0
                            .checked_sub(by)
                            .map_err(|_| BridgeError::InvalidTime)?
                    } else {
                        layer
                            .out_point
                            .0
                            .checked_sub(layer.in_point.0)
                            .map_err(|_| BridgeError::InvalidTime)?
                    };
                    for mut layer in std::iter::once(layer).chain(beside) {
                        if fills {
                            layer.out_point = layer
                                .in_point
                                .add_dur(Duration(length))
                                .map_err(|_| BridgeError::InvalidTime)?;
                        }
                        shift(&mut layer, Duration(by))?;
                        layers.push(layer);
                    }
                    if end_to_end {
                        start = by
                            .checked_add(length)
                            .map_err(|_| BridgeError::InvalidTime)?;
                    }
                }
                ItemReference::Composition(item) if !audio_only => {
                    let inner = doc.comp(item.id).ok_or(BridgeError::InvalidComp)?;
                    let mut layer = crate::edits::precomp_layer(&doc, comp, inner);
                    if comp.automatic_duration() {
                        layer.out_point = CompTime(inner.duration.0);
                    }
                    shift(&mut layer, Duration(origin))?;
                    let name = lumit_core::edits::layers::track_name(
                        comp.layers.iter().chain(&layers).map(|l| l.name.as_str()),
                        true,
                    );
                    let (picture, sound) =
                        crate::editorial_placement::separate_precomp_sound(&doc, layer, name)?;
                    layers.push(picture);
                    layers.extend(sound);
                }
                ItemReference::Solid(item) if !audio_only => {
                    let solid = doc.solid(item.id).ok_or(BridgeError::InvalidItem)?;
                    let mut layer = crate::edits::base_layer(
                        solid.name.clone(),
                        LayerKind::Solid { def: solid.id },
                        comp.duration.0,
                        crate::edits::centred_transform(
                            f64::from(solid.width),
                            f64::from(solid.height),
                            comp.width,
                            comp.height,
                        ),
                    );
                    shift(&mut layer, Duration(origin))?;
                    layers.push(layer);
                }
                _ => return Err(BridgeError::InvalidItem),
            }
        }
        if layers.is_empty() {
            return Ok(Vec::new());
        }
        let model = layers
            .iter()
            .any(|l| matches!(l.kind, LayerKind::Model { .. }));
        let mut placed = Vec::with_capacity(layers.len());
        let mut ops = Vec::with_capacity(layers.len());
        for (offset, mut layer) in layers.into_iter().enumerate() {
            crate::edits::solo_on_arrival(&mut layer, comp.layers.iter());
            if let Some((x, y)) = position.filter(|_| !layer.audio_only) {
                layer.transform.position_x = Property::fixed(x);
                layer.transform.position_y = Property::fixed(y);
            }
            placed.push(LayerReference::new(self.project, self.id, layer.id));
            ops.push(Op::AddLayer {
                comp: self.id,
                index: index + offset,
                layer: Box::new(layer),
            });
        }
        if model {
            for light in Self::first_lights(comp, light_names.as_deref()) {
                ops.push(Op::AddLayer {
                    comp: self.id,
                    index: 0,
                    layer: Box::new(light),
                });
            }
        }
        let op = if ops.len() == 1 {
            ops.pop().ok_or(BridgeError::InvalidLayer)?
        } else {
            Op::Batch { ops }
        };
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        if !proj
            .store
            .commit_if_current(&doc, op)
            .map_err(BridgeError::OpError)?
        {
            return Err(BridgeError::StaleEdit);
        }
        Ok(placed)
    }

    /// Add 3D shape `entry` of the menu (cube, sphere, cylinder, cone, torus,
    /// plane, then pyramid) at comp point `at`, or the comp's centre. In a
    /// comp with no lights it brings the lights a 3D model does, named by
    /// `light_names`, in the same undo step.
    #[frb(sync)]
    pub fn add_mesh_layer(
        &self,
        entry: u32,
        row: Option<u32>,
        at: Option<Vec<f64>>,
        light_names: Option<Vec<String>>,
    ) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        let mut layer = lumit_core::mesh_shape::mesh_layer(&comp, entry as usize)
            .ok_or(BridgeError::InvalidParam)?;
        if let Some([x, y]) = at.as_deref() {
            layer.transform.position_x = Property::fixed(*x);
            layer.transform.position_y = Property::fixed(*y);
        }
        crate::edits::solo_on_arrival(&mut layer, comp.layers.iter());
        let id = layer.id;
        let mut ops = vec![Op::AddLayer {
            comp: self.id,
            index: insert_row(row, comp.layers.len()),
            layer: Box::new(layer),
        }];
        for light in Self::first_lights(&comp, light_names.as_deref()) {
            ops.push(Op::AddLayer {
                comp: self.id,
                index: 0,
                layer: Box::new(light),
            });
        }
        self.commit(Op::Batch { ops })?;
        Ok(LayerReference::new(self.project, self.id, id))
    }

    /// The Key and Ambient lights a comp with no lights gets from its first
    /// model or solid layer, so that isn't drawn as a flat silhouette. Nothing
    /// for a comp that has a light. Named by `names` (ambient, then key) when
    /// given.
    #[frb(ignore)]
    pub(crate) fn first_lights(
        comp: &lumit_core::model::Composition,
        names: Option<&[String]>,
    ) -> Vec<Layer> {
        if comp
            .layers
            .iter()
            .any(|l| matches!(l.kind, LayerKind::Light { .. }))
        {
            return Vec::new();
        }
        // Ambient (4) and Parallel (3), as Layer > New > Light makes them.
        let mut ambient = Self::light_layer(comp, 4);
        let mut key = Self::key_light(comp);
        if let Some([a, k]) = names {
            ambient.name.clone_from(a);
            key.name.clone_from(k);
        }
        if let LayerKind::Light { light } = &mut ambient.kind {
            light.intensity = Property::fixed(25.0);
        }
        let mut lights = [key, ambient];
        for light in &mut lights {
            crate::edits::solo_on_arrival(light, comp.layers.iter());
        }
        lights.into()
    }

    /// The Key light the first 3D model in a comp brings, marked so that lights
    /// made from a model's file can take its place if nobody has touched it.
    #[frb(ignore)]
    pub(crate) fn key_light(comp: &lumit_core::model::Composition) -> Layer {
        let mut key = Self::light_layer(comp, 3);
        key.name = "Key light".into();
        // Up and to the left, about 45 degrees each way from the lens, so the
        // model shows its shape.
        let w = f64::from(comp.width);
        key.transform.position_x = Property::fixed(w * 0.15);
        key.transform.position_y = Property::fixed(f64::from(comp.height) * 0.5 - w * 0.35);
        key.transform.position_z = Property::fixed(-w * 0.5);
        if let LayerKind::Light { light } = &mut key.kind {
            light.casts_shadows = true;
            light.shadow_diffusion = Property::fixed(f64::from(comp.width) * 0.01);
        }
        key.extra.insert(AUTO_KEY.into(), true.into());
        key
    }

    /// The Light layer [`Self::add_light_layer`] makes in `comp`.
    #[frb(ignore)]
    pub(crate) fn light_layer(
        comp: &lumit_core::model::Composition,
        kind: u32,
    ) -> lumit_core::model::Layer {
        use lumit_core::anim::Property;
        use lumit_core::model::{LightDef, LightKind, TransformGroup};

        let kind = match kind {
            1 => LightKind::Spot,
            2 => LightKind::Area,
            3 => LightKind::Parallel,
            4 => LightKind::Ambient,
            5 => LightKind::Environment,
            _ => LightKind::Point,
        };
        let (w, h) = (f64::from(comp.width), f64::from(comp.height));
        let light = Box::new(LightDef {
            kind,
            size: [Property::fixed(w * 0.2), Property::fixed(h * 0.2)],
            two_node: true,
            point_of_interest: [
                Property::fixed(w * 0.5),
                Property::fixed(h * 0.5),
                Property::zero(),
            ],
            ..LightDef::default()
        });
        let name = match kind {
            LightKind::Point => "Point light",
            LightKind::Spot => "Spot light",
            LightKind::Area => "Area light",
            LightKind::Parallel => "Parallel light",
            LightKind::Ambient => "Ambient light",
            LightKind::Environment => "Environment light",
        };
        crate::edits::base_layer(
            name.into(),
            lumit_core::model::LayerKind::Light { light },
            comp.duration.0,
            TransformGroup {
                position_x: Property::fixed(w * 0.4),
                position_y: Property::fixed(h * 0.35),
                position_z: Property::fixed(-w * 0.35),
                ..TransformGroup::default()
            },
        )
    }
}

/// Lay staged `effects` over layer `index` in `comp`, a copy made for a
/// preview. A depth being dragged up from nought shows lit as it will land.
#[frb(ignore)]
pub(crate) fn stage_rows(
    comp: &mut lumit_core::model::Composition,
    index: usize,
    effects: Vec<lumit_core::model::EffectInstance>,
) {
    let Some(layer) = comp.layers.get_mut(index) else {
        return;
    };
    let was = lumit_core::extrude::is_extruded(layer);
    lumit_render::model_material::stage(layer, effects);
    if !was && lumit_core::extrude::is_extruded(layer) {
        // At the end, so the layer's own place in the stack doesn't move.
        let lights = CompositionReference::first_lights(comp, None);
        comp.layers.extend(lights);
    }
}

/// Move a layer and what it holds later by `by`.
pub(super) fn shift(layer: &mut Layer, by: Duration) -> Result<(), BridgeError> {
    let at = |t: CompTime| t.add_dur(by).map_err(|_| BridgeError::InvalidTime);
    layer.in_point = at(layer.in_point)?;
    layer.out_point = at(layer.out_point)?;
    layer.start_offset = at(layer.start_offset)?;
    Ok(())
}

pub struct PendingMedia {
    pub(crate) items: Vec<PendingFile>,
}

pub(crate) struct PendingFile {
    pub(crate) item: lumit_core::model::FootageItem,
    #[cfg(feature = "media")]
    pub(crate) info: std::sync::Arc<lumit_media::probe::MediaProbe>,
}

#[frb(non_opaque)]
pub struct BridgeTimelineMedia {
    pub pending: RustOpaque<crate::api::place::PendingMedia>,
    pub seconds: Vec<f64>,
    pub sources: Vec<BridgeSourceDrag>,
}

pub fn prepare_timeline_media(
    paths: Vec<String>,
    sources: Vec<BridgeSourceDrag>,
) -> Result<Option<BridgeTimelineMedia>, BridgeError> {
    if paths.is_empty() || paths.len() != sources.len() {
        return Err(BridgeError::InvalidItem);
    }
    #[cfg(not(feature = "media"))]
    return Ok(None);
    #[cfg(feature = "media")]
    {
        let mut files = Vec::new();
        let mut seconds = Vec::new();
        let mut inputs = Vec::new();
        let mut runs = std::collections::HashSet::new();
        let mut listing = crate::listing::Listing::default();
        for (path, source) in paths.into_iter().zip(sources) {
            let item = ProjectReference::footage_listed(&path, &mut listing)?;
            if item.sequence.is_some() && !runs.insert(item.media.absolute_path.clone()) {
                continue;
            }
            let file =
                FootageReference::source_file(item.media.absolute_path.clone().into(), &item);
            let Some(info) = crate::probe::ensure_probed(file) else {
                return Ok(None);
            };
            let marks = source.trim.read()?;
            let span = crate::probe::editorial_span(&info);
            let start = marks.in_point.unwrap_or(Rational::ZERO);
            let length = marks
                .out_point
                .or_else(|| span.duration())
                .map(|end| end.to_f64() - start.to_f64());
            seconds.push(length.unwrap_or(0.0));
            files.push(PendingFile { item, info });
            inputs.push(source);
        }
        Ok(Some(BridgeTimelineMedia {
            pending: RustOpaque::new(PendingMedia { items: files }),
            seconds,
            sources: inputs,
        }))
    }
}

impl ProjectReference {
    #[frb(sync)]
    pub fn begin_timeline_drop(
        &self,
        pending: RustOpaque<crate::api::place::PendingMedia>,
    ) -> Result<Vec<FootageReference>, BridgeError> {
        use lumit_core::model::ProjectItem;
        let project = self.state()?;
        let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = state.store.snapshot();
        let mut ops = Vec::new();
        let mut refs = Vec::new();
        let key = |p: &std::path::Path| {
            let s = p.to_string_lossy();
            if cfg!(windows) {
                s.replace('/', "\\").to_lowercase()
            } else {
                s.into_owned()
            }
        };
        let mut known = std::collections::HashMap::new();
        for entry in &doc.items {
            if let ProjectItem::Footage(f) = entry {
                if f.source_layer.is_none() {
                    if let Some(path) = FootageReference::stored_path(state.path.as_deref(), f) {
                        known
                            .entry((key(&path), f.sequence.is_some()))
                            .or_insert(f.id);
                    }
                }
            }
        }
        for file in &pending.items {
            let item = &file.item;
            let id = *known
                .entry((
                    key(std::path::Path::new(&item.media.absolute_path)),
                    item.sequence.is_some(),
                ))
                .or_insert_with(|| {
                    ops.push(Op::AddItem {
                        index: doc.items.len() + ops.len(),
                        item: Box::new(ProjectItem::Footage(item.clone())),
                    });
                    item.id
                });
            refs.push(FootageReference::new(self.id, id));
        }
        if !state.store.begin_own_undo_group() {
            return Err(BridgeError::StaleEdit);
        }
        if !ops.is_empty() {
            if let Err(e) = state.store.commit(Op::Batch { ops }) {
                state.store.end_undo_group();
                return Err(BridgeError::OpError(e));
            }
        }
        Ok(refs)
    }
}
