//! The layer and asset defaults both frontends build from.
//!
//! # In plain terms
//!
//! When you add a solid, or place footage, something has to decide how big it
//! is, where its anchor sits and how long it lasts. These are those decisions,
//! in one place — because the egui frontend and the Flutter one must produce
//! *identical* layers, and two copies of "a new solid is comp-sized and white"
//! would drift the first time one was changed.
//!
//! Everything here is pure: it takes a document or a few numbers and returns
//! ops or values. Nothing commits, and nothing reaches for global state.

use lumit_core::model::{
    EffectValue, Folder, Layer, LayerKind, LinearColour, ProjectItem, SolidDef, Switches,
    TransformGroup,
};
use lumit_core::ops::{AutoFolderKind, Op};
use lumit_core::time::{CompTime, Rational};
use std::collections::BTreeSet;
use uuid::Uuid;

pub(crate) use layer_copies::fresh_clip_ties;
pub use layer_copies::{layer_copies, layer_copy_among, ClipTies};

mod precompose;
mod precompose_group;

pub fn centred_transform(nat_w: f64, nat_h: f64, comp_w: u32, comp_h: u32) -> TransformGroup {
    use lumit_core::anim::Property;
    TransformGroup {
        anchor_x: Property::fixed(nat_w * 0.5),
        anchor_y: Property::fixed(nat_h * 0.5),
        position_x: Property::fixed(f64::from(comp_w) * 0.5),
        position_y: Property::fixed(f64::from(comp_h) * 0.5),
        ..TransformGroup::default()
    }
}

/// A fresh Camera layer for `comp` (docs/impl/camera.md §1): the eye sits
/// the After Effects 50 mm zoom behind the comp centre looking down +z, the
/// point of interest is the centre, and the focus is on that plane. A camera
/// made this way changes no picture. `solve_link` makes it a solved camera.
pub fn fresh_camera(
    comp: &lumit_core::model::Composition,
    name: String,
    solve_link: Option<Uuid>,
) -> Layer {
    use lumit_core::anim::Property;
    let (w, h) = (f64::from(comp.width), f64::from(comp.height));
    let zoom = lumit_core::camera::default_zoom(w);
    let at = (w * 0.5, h * 0.5, 0.0);
    base_layer(
        name,
        LayerKind::Camera {
            zoom: Property::fixed(zoom),
            solve_link,
            correction_base: None,
            options: Box::new(lumit_core::camera_options::CameraOptions::fresh(zoom, at)),
        },
        comp.duration.0,
        TransformGroup {
            position_x: Property::fixed(at.0),
            position_y: Property::fixed(at.1),
            position_z: Property::fixed(-zoom),
            ..TransformGroup::default()
        },
    )
}

pub fn base_layer(
    name: String,
    kind: LayerKind,
    out: Rational,
    mut transform: TransformGroup,
) -> Layer {
    let label = kind.default_label();
    // Nothing lights a camera, a light or a null, so it keeps the material
    // a file leaves out.
    if matches!(
        kind,
        LayerKind::Camera { .. } | LayerKind::Light { .. } | LayerKind::Null
    ) {
        transform.material = Box::new(lumit_core::model::Material::legacy());
    }
    Layer {
        markers: Vec::new(),
        graph: Default::default(),
        id: Uuid::now_v7(),
        name,
        kind,
        in_point: CompTime(Rational::ZERO),
        out_point: CompTime(out),
        start_offset: CompTime(Rational::ZERO),
        transform,
        matte: None,
        parent: None,
        label,
        volume_db: lumit_core::anim::Property::zero(),
        pan: lumit_core::anim::Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: Default::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: lumit_core::model::BlendMode::Normal,
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

/// A layer born into a composition that already has a solo up wears solo too.
///
/// **In plain terms.** While something is soloed the comp shows only that
/// layer, so anything added lands invisible and inaudible — you add a solid and
/// nothing happens. Adding it soloed puts it where it was just asked for.
///
/// Counted the way the two halves of solo are counted: a layer with a
/// picture asks whether any layer that *draws* is soloed, an Audio layer
/// whether another Audio layer is. The mixer also counts a soloed footage
/// layer with sound, but that takes a probe of the file, which this cannot
/// make. A Camera, a Light and a Null are
/// left out of it in both directions ([`Layer::can_adjust`] is the same "shows
/// something in the Viewer" question): none of them draws, so soloing one would
/// blank the comp, and they are chosen by their visible switch and never by
/// solo, so they work in a soloed comp untouched.
///
/// `existing` is what the comp holds around the newcomer, as an iterator
/// because Pre-compose asks with the layers it is packing away left out. The
/// switch is only ever set, never cleared: a pasted layer that was soloed where
/// it was copied from stays soloed.
pub fn solo_on_arrival<'a>(layer: &mut Layer, mut existing: impl Iterator<Item = &'a Layer>) {
    let audio_only = layer.audio_only;
    if !audio_only && !layer.can_adjust() {
        return;
    }
    layer.switches.solo |= existing.any(|l| l.switches.solo && l.audio_only == audio_only);
}

/// The ops that guarantee `kind`'s auto-filing folder exists, plus its id —
/// `lumit-ui`'s `ensure_auto_folder_ops`, tracked by id so renaming or nesting
/// the folder keeps the habit.
pub fn ensure_auto_folder_ops(
    doc: &lumit_core::model::Document,
    kind: AutoFolderKind,
) -> (Uuid, Vec<Op>) {
    let slot = match kind {
        AutoFolderKind::Solids => doc.auto_folders.solids,
        AutoFolderKind::Compositions => doc.auto_folders.compositions,
        AutoFolderKind::Templates => doc.auto_folders.templates,
    };
    if let Some(id) = slot {
        if doc.folder(id).is_some() {
            return (id, Vec::new());
        }
    }
    let id = Uuid::now_v7();
    let name = match kind {
        AutoFolderKind::Solids => "Solids",
        AutoFolderKind::Compositions => "Compositions",
        AutoFolderKind::Templates => "Graphics templates",
    };
    (
        id,
        vec![
            Op::AddItem {
                index: doc.items.len(),
                item: Box::new(ProjectItem::Folder(Folder {
                    id,
                    name: name.into(),
                    children: Vec::new(),
                    extra: serde_json::Map::new(),
                })),
            },
            Op::SetAutoFolder {
                kind,
                folder: Some(id),
            },
        ],
    )
}

/// The op that files `item` into `folder` (appended). The folder may have been
/// created earlier in the same batch, so its children start empty then.
pub fn file_into_folder_op(doc: &lumit_core::model::Document, folder: Uuid, item: Uuid) -> Op {
    let mut children = doc
        .folder(folder)
        .map(|f| f.children.clone())
        .unwrap_or_default();
    children.push(item);
    Op::SetFolderChildren { folder, children }
}

/// The ops that add one fresh comp-sized white solid asset, filed in the Solids
/// auto-folder, plus its id and the name it was given ("White solid N").
///
/// Two callers ask for exactly this: **New solid**, which then adds a layer
/// pointing at it, and the Modes column's adjustment toggle turned back off,
/// which has to hand an adjustment layer a picture of its own again.
pub fn white_solid_ops(
    doc: &lumit_core::model::Document,
    width: u32,
    height: u32,
) -> (Uuid, String, Vec<Op>) {
    let (folder, mut ops) = ensure_auto_folder_ops(doc, AutoFolderKind::Solids);

    let def = Uuid::now_v7();
    let solids = doc
        .items
        .iter()
        .filter(|i| matches!(i, ProjectItem::Solid(_)))
        .count();
    let name = format!("White solid {}", solids + 1);

    // The folder op may itself be an AddItem, so the index has to account for
    // what this batch has already inserted.
    let added = ops
        .iter()
        .filter(|o| matches!(o, Op::AddItem { .. }))
        .count();
    ops.push(Op::AddItem {
        index: doc.items.len() + added,
        item: Box::new(ProjectItem::Solid(SolidDef {
            id: def,
            name: name.clone(),
            colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
            width,
            height,
            extra: serde_json::Map::new(),
        })),
    });
    ops.push(file_into_folder_op(doc, folder, def));

    (def, name, ops)
}

/// A fresh Null layer for `comp`: an invisible layer with no source of its
/// own, carrying only a transform, for parenting rigs. It has no size, so only
/// its position is centred and the anchor stays at the origin.
pub fn null_layer(comp: &lumit_core::model::Composition) -> Layer {
    use lumit_core::anim::Property;
    base_layer(
        "Null".into(),
        LayerKind::Null,
        comp.duration.0,
        TransformGroup {
            position_x: Property::fixed(f64::from(comp.width) * 0.5),
            position_y: Property::fixed(f64::from(comp.height) * 0.5),
            ..TransformGroup::default()
        },
    )
}

/// A fresh Solid layer for `comp`, comp-sized, white and centred, and the ops
/// that add the solid asset it shows ([`white_solid_ops`]). The layer itself
/// is left for the caller to add.
pub fn white_solid_layer(
    doc: &lumit_core::model::Document,
    comp: &lumit_core::model::Composition,
) -> (Layer, Vec<Op>) {
    let (def, name, ops) = white_solid_ops(doc, comp.width, comp.height);
    let layer = base_layer(
        name,
        LayerKind::Solid { def },
        comp.duration.0,
        centred_transform(
            f64::from(comp.width),
            f64::from(comp.height),
            comp.width,
            comp.height,
        ),
    );
    (layer, ops)
}

/// A fresh Precomp layer placing comp `inner` into comp `outer`, centred and
/// as long as `outer`. The layer is left for the caller to add.
pub fn precomp_layer(
    doc: &lumit_core::model::Document,
    outer: &lumit_core::model::Composition,
    inner: &lumit_core::model::Composition,
) -> Layer {
    let mut layer = base_layer(
        inner.name.clone(),
        LayerKind::Precomp { comp: inner.id },
        outer.duration.0,
        centred_transform(
            f64::from(inner.width),
            f64::from(inner.height),
            outer.width,
            outer.height,
        ),
    );
    // The comp's own markers come with it as the layer's: a
    // composition dropped into another is a piece of material, and its
    // beats are part of what you are placing. Copied, not referenced —
    // from here they are this layer's, and editing them never reaches back
    // into the composition they came from. New ids for the same reason.
    layer.markers = inner
        .markers
        .iter()
        .map(|m| lumit_core::markers::Marker {
            id: Uuid::now_v7(),
            ..m.clone()
        })
        .collect();
    // Placing a node graph places its Inputs with it
    // (docs/impl/node-graph-comp.md §5.3), so the layer's rows are there
    // to be edited from the moment it lands.
    layer.graph_inputs = graph_inputs_for(doc, inner.id);
    layer
}

/// A fresh `node_graph` instance bound to the node graph `comp`, the Inputs a
/// Precomp layer of it carries (docs/impl/node-graph-comp.md §5.3).
///
/// Seeded at the **graph's own** frame size rather than the placing comp's: the
/// picture the Inputs feed is made in the graph's frame, which is where a
/// positional default belongs. `None` when `comp` is not a node graph.
pub fn graph_inputs_for(
    doc: &lumit_core::model::Document,
    comp: Uuid,
) -> Option<lumit_core::model::EffectInstance> {
    let placed = doc.comp(comp)?;
    let graph = placed.graph.as_ref()?;
    let mut instance = lumit_core::fx::builtins::instantiate_for_raster(
        lumit_core::comp_graph::NODE_GRAPH,
        f64::from(placed.width),
        f64::from(placed.height),
    )?;
    lumit_core::fx::effects::node_graph::bind(&mut instance, comp, graph);
    Some(instance)
}

/// A stable machine key for a [`FxCategory`] (the variant in snake_case) — the
/// grouping key the Dart Effects browser sorts and headers by.
///
/// Shared with the frb surface (`api::effect::list_effects`) rather than
/// restated there, so the two frontends cannot disagree about a category key.
/// **It therefore has to move rather than die when v0 is deleted.**
pub fn fx_category_key(cat: lumit_core::fx::schema::FxCategory) -> &'static str {
    use lumit_core::fx::schema::FxCategory;
    match cat {
        FxCategory::BlurSharpen => "blur_sharpen",
        FxCategory::Colour => "colour",
        FxCategory::Distortion => "distortion",
        FxCategory::Generate => "generate",
        FxCategory::Textures => "textures",
        FxCategory::Points => "points",
        FxCategory::Stylise => "stylise",
        FxCategory::Temporal => "temporal",
        FxCategory::Transition => "transition",
        FxCategory::Utility => "utility",
        // The same key a hosted audio plugin is filed under
        // (`api::effect::NAMESPACE_AUDIO`), on purpose: a built-in and a
        // plugin belong under one Audio heading, and two keys would draw two.
        FxCategory::Audio => "audio",
        FxCategory::Compositing => "compositing",
        FxCategory::Controls => "controls",
        FxCategory::Drivers => "drivers",
        FxCategory::SiceliotDrivers => "siceliot_drivers",
    }
}

/// Hidden copies that keep the parent and matte links a Pre-compose would cut.
///
/// `inside` are copies of layers left outside that a moving layer leans on,
/// and `outside` are copies of moving layers that a layer left outside leans
/// on. Each map takes the original's id to its copy's on that side.
#[derive(Default)]
pub struct LinkCopies {
    pub inside: Vec<Layer>,
    pub inside_ids: std::collections::HashMap<Uuid, Uuid>,
    pub outside: Vec<Layer>,
    pub outside_ids: std::collections::HashMap<Uuid, Uuid>,
}

fn picture_rows(layer: &mut Layer) -> impl Iterator<Item = &mut Uuid> {
    let (mut own, mut materials) = (Vec::new(), None);
    match &mut layer.kind {
        LayerKind::Light { light } => {
            let e = &mut light.environment;
            own = vec![&mut e.source, &mut e.background_source];
        }
        LayerKind::Camera { solve_link, .. } => own = vec![solve_link],
        LayerKind::Model { settings, .. } => materials = Some(&mut settings.materials),
        _ => {}
    }
    (layer.effects.iter_mut())
        .chain(&mut layer.graph.nodes)
        .chain(materials.into_iter().flatten().flatten())
        .flat_map(|e| &mut e.params)
        .filter_map(|p| match &mut p.value {
            EffectValue::Layer(id) => Some(id),
            _ => None,
        })
        .chain(own)
        .flatten()
}

fn repoint_effects(layer: &mut Layer, ids: &std::collections::HashMap<Uuid, Uuid>) {
    for id in picture_rows(layer) {
        *id = ids.get(id).copied().unwrap_or(*id);
    }
    if let LayerKind::Text { document } = &mut layer.kind {
        for a in &mut document.animators {
            for id in std::iter::once(&mut a.selector)
                .chain(&mut a.selectors)
                .filter_map(|s| s.target.as_mut())
            {
                *id = ids.get(id).copied().unwrap_or(*id);
            }
        }
    }
}

/// The copies [`LinkCopies`] describes, for `moving` leaving `layers`.
///
/// A copy is hidden and silent, so the picture keeps one of each layer, and
/// it takes its parent chain with it: a parent that is not on the copy's side
/// is copied too.
pub fn link_copies(layers: &[Layer], moving: &[Uuid]) -> LinkCopies {
    use std::collections::HashMap;

    fn links(layer: &Layer) -> impl Iterator<Item = Uuid> + '_ {
        let animators = match &layer.kind {
            LayerKind::Text { document } => document.animators.as_slice(),
            _ => &[],
        };
        layer
            .parent
            .into_iter()
            .chain(layer.matte.iter().map(|m| m.layer))
            .chain(
                picture_rows(&mut layer.clone())
                    .map(|id| *id)
                    .collect::<Vec<_>>(),
            )
            .chain(
                (animators.iter())
                    .flat_map(lumit_core::text::TextAnimator::all_selectors)
                    .filter(|s| s.kind == lumit_core::text::selector::SelectorKind::Proximity)
                    .filter_map(|s| s.target),
            )
    }

    /// The copy of `id` on the side `here` says yes to, made once.
    fn copy_of(
        layers: &[Layer],
        id: Uuid,
        here: &dyn Fn(Uuid) -> bool,
        copies: &mut Vec<Layer>,
        ids: &mut HashMap<Uuid, Uuid>,
    ) -> Option<Uuid> {
        if let Some(made) = ids.get(&id) {
            return Some(*made);
        }
        let mut copy = crate::edits::layer_copy(layers.iter().find(|l| l.id == id)?)?;
        ids.insert(id, copy.id);
        copy.switches.visible = false;
        copy.switches.audible = false;
        copy.switches.solo = false;
        copy.matte = None;
        crate::fx::effects::particulate::systems::settle(&mut copy.effects);
        copy.parent = match copy.parent {
            Some(p) if !here(p) => copy_of(layers, p, here, copies, ids),
            kept => kept,
        };
        for target in links(&copy).collect::<Vec<_>>() {
            if !here(target) && layers.iter().any(|l| l.id == target) {
                copy_of(layers, target, here, copies, ids);
            }
        }
        repoint_effects(&mut copy, ids);
        copies.push(copy);
        Some(ids[&id])
    }

    let known = |id: Uuid| layers.iter().any(|l| l.id == id);
    let inside = |id: Uuid| moving.contains(&id);
    let outside = |id: Uuid| !moving.contains(&id);
    let mut out = LinkCopies::default();
    for layer in layers {
        let mover = inside(layer.id);
        for target in links(layer).filter(|t| known(*t) && inside(*t) != mover) {
            if mover {
                copy_of(
                    layers,
                    target,
                    &inside,
                    &mut out.inside,
                    &mut out.inside_ids,
                );
            } else {
                copy_of(
                    layers,
                    target,
                    &outside,
                    &mut out.outside,
                    &mut out.outside_ids,
                );
            }
        }
    }
    out
}

pub struct Precompose<'a> {
    /// The layers to pack, in any order.
    pub layers: &'a [Uuid],
    /// The new comp's name. Blank names it "Pre-comp" and a number.
    pub name: String,
    pub leave_attributes: bool,
    pub adjust_duration: bool,
    pub group: Option<Uuid>,
    pub keep_group: bool,
    /// How long a layer's source runs and how large it is in pixels, where it
    /// can be known: a nested comp's, or a footage file's once probed.
    pub source_length: &'a dyn Fn(&Layer) -> Option<lumit_core::time::Duration>,
    pub source_size: &'a dyn Fn(&Layer) -> Option<(u32, u32)>,
}

/// The ops that pack layers of `comp` into a new comp and put a Precomp layer
/// in their place, and that layer's id. Committed as one [`Op::Batch`], one
/// undo step puts the layers back.
///
/// `leave_attributes` is the dialogue's first choice, and only ever offered
/// for a single layer: the layer moves into the new comp stripped back to
/// its source, and its transform, effects, masks, retime, blend and
/// switches stay behind on the Precomp layer, so the picture is unchanged
/// but the attributes now act on the nested comp. Asking for it with more
/// than one layer is refused rather than half-applied. Without it every
/// layer moves whole, and the Precomp layer is a plain centred one.
///
/// `adjust_duration` trims the new comp to the selection's own span: its
/// duration becomes `max(out) - min(in)`, every packed layer shifts back by
/// `min(in)`, and the Precomp layer spans that same stretch with a start
/// offset that lines inner time zero up with it. Without it the new comp is
/// as long as this one and nothing moves in time at all: every packed layer
/// keeps the times it had, and the Precomp layer spans the whole comp.
///
/// The layers go in at the depth of the topmost one, so a precompose in
/// the middle of a stack does not send it to the front. The comp auto-files
/// into the Compositions folder however it was made.
///
/// A parent or matte link that would cross the new comp's edge is kept by
/// a hidden copy of the layer at the far end, made on the near side with
/// its parent chain ([`link_copies`]), so the picture does not change.
pub fn precompose_ops(
    doc: &lumit_core::model::Document,
    comp: &lumit_core::model::Composition,
    asked: Precompose<'_>,
) -> Result<(Vec<Op>, Uuid), lumit_core::ops::OpError> {
    precompose::precompose_ops(doc, comp, asked)
}

pub fn can_precompose_group_contents(
    comp: &lumit_core::model::Composition,
    group: Uuid,
) -> Result<bool, lumit_core::ops::OpError> {
    precompose_group::GroupPack::new(comp, group).map(|pack| pack.without_root().is_ok())
}

/// Hand `f` every composition id `comp` names: a Precomp layer's, a Sequence
/// clip's, a node graph Read box's or a template copy's picture (which may be
/// any project item) and a Node graph effect's. What `f` writes back is what the comp then names.
pub fn visit_comp_refs(comp: &mut lumit_core::model::Composition, f: &mut dyn FnMut(&mut Uuid)) {
    use lumit_core::comp_graph::GraphNode;
    use lumit_core::fx::effects::{node_graph, template};

    fn effects(list: &mut [lumit_core::model::EffectInstance], f: &mut dyn FnMut(&mut Uuid)) {
        for inst in list {
            if inst.effect.match_name != lumit_core::comp_graph::NODE_GRAPH {
                continue;
            }
            let Some(was) = node_graph::comp_of(inst) else {
                continue;
            };
            let mut id = was;
            f(&mut id);
            follow(inst, id);
        }
    }

    fn follow(inst: &mut lumit_core::model::EffectInstance, comp: Uuid) {
        if node_graph::comp_of(inst).is_none_or(|was| was == comp) {
            return;
        }
        if let Some(serde_json::Value::Object(bound)) = inst.extra.get_mut(node_graph::EXTRA_KEY) {
            bound.insert("comp".into(), comp.to_string().into());
        }
    }

    for layer in &mut comp.layers {
        if let Some(inputs) = &mut layer.graph_inputs {
            template::visit_pictures(inputs, f);
        }
        match &mut layer.kind {
            LayerKind::Precomp { comp } => {
                f(comp);
                // A copy of a graphics template keeps its values for the
                // composition it places, by id, so they follow it.
                if let Some(inputs) = &mut layer.graph_inputs {
                    template::rebind(inputs, *comp);
                    follow(inputs, *comp);
                }
            }
            LayerKind::Sequence { clips } => {
                for clip in clips {
                    if let Some(inputs) = &mut clip.inputs {
                        template::visit_pictures(inputs, f);
                    }
                    if let lumit_core::sequence::ClipSource::Comp(id) = &mut clip.source {
                        f(id);
                        if let Some(inputs) = &mut clip.inputs {
                            template::rebind(inputs, *id);
                            follow(inputs, *id);
                        }
                    }
                    effects(&mut clip.effects, f);
                    for take in &mut clip.takes {
                        if let lumit_core::sequence::ClipSource::Comp(id) = &mut take.source {
                            f(id);
                        }
                    }
                }
            }
            _ => {}
        }
        effects(&mut layer.effects, f);
    }
    for group in &mut comp.groups {
        effects(&mut group.effects, f);
    }
    if let Some(graph) = &mut comp.graph {
        for node in &mut graph.nodes {
            match node {
                GraphNode::Read { item, .. } => f(item),
                GraphNode::Fx(inst) => effects(std::slice::from_mut(inst), f),
                _ => {}
            }
        }
    }
}

/// The compositions `comp` nests directly, each once, in the order met.
pub fn nested_comps(
    doc: &lumit_core::model::Document,
    comp: &lumit_core::model::Composition,
) -> Vec<Uuid> {
    let mut found = Vec::new();
    visit_comp_refs(&mut comp.clone(), &mut |id| {
        if doc.comp(*id).is_some() && !found.contains(id) {
            found.push(*id);
        }
    });
    found
}

#[must_use]
pub fn reached_comps(doc: &lumit_core::model::Document, comp: Uuid) -> BTreeSet<Uuid> {
    let mut reached = BTreeSet::new();
    let mut next = vec![comp];
    while let Some(id) = next.pop() {
        let Some(found) = doc.comp(id) else {
            continue;
        };
        if reached.insert(id) {
            next.extend(nested_comps(doc, found));
        }
    }
    reached
}

#[must_use]
pub fn reached_footage(doc: &lumit_core::model::Document, comp: Uuid) -> Vec<Uuid> {
    let comps: Vec<_> = (reached_comps(doc, comp).into_iter())
        .filter_map(|id| doc.comp(id))
        .collect();
    (doc.items.iter())
        .filter(|item| matches!(item, lumit_core::model::ProjectItem::Footage(_)))
        .map(lumit_core::model::ProjectItem::id)
        .filter(|id| comps.iter().any(|c| crate::model::comp_places(c, *id)))
        .collect()
}

pub fn nests(
    doc: &lumit_core::model::Document,
    inner: &lumit_core::model::Composition,
    outer: Uuid,
) -> bool {
    let mut below = nested_comps(doc, inner);
    let mut seen = Vec::new();
    while let Some(id) = below.pop() {
        if id == outer {
            return true;
        }
        if let Some(c) = doc.comp(id).filter(|_| !seen.contains(&id)) {
            seen.push(id);
            below.extend(nested_comps(doc, c));
        }
    }
    false
}

/// Give everything `comps` hold fresh ids: layers, effects, graph boxes,
/// masks, clips, markers, anything stored with an `id` of its own. Whatever
/// names one of them inside `comps` (a parent, a matte, a layer parameter, a
/// wire, a box's place) follows it to the new id. What they name outside
/// keeps pointing where it did. The comps' own ids are left alone.
pub fn fresh_ids(comps: &mut [lumit_core::model::Composition]) -> Option<()> {
    let mut values: Vec<_> = comps
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<_, _>>()
        .ok()?;
    refresh_ids(&mut values, comps.iter().map(|comp| comp.id));
    for (comp, value) in comps.iter_mut().zip(values) {
        *comp = serde_json::from_value(value).ok()?;
    }
    Some(())
}

pub fn item_notes(doc: &lumit_core::model::Document, from: Uuid, to: Uuid) -> Vec<Op> {
    use lumit_core::transcript::TranscriptEdit;
    let mut ops = Vec::new();
    if let Some(label) = doc.item_labels.get(&from).copied() {
        ops.push(Op::SetItemLabel { id: to, label });
    }
    if let Some(comment) = doc.item_comments.get(&from).cloned() {
        ops.push(Op::SetItemComment { id: to, comment });
    }
    if let Some(proxy) = doc.proxies.get(&from).cloned() {
        ops.push(Op::SetItemProxy {
            id: to,
            proxy: Some(Box::new(proxy)),
        });
    }
    if let Some(trim) = doc.footage_trims.get(&from).cloned() {
        ops.push(Op::SetFootageTrim {
            id: to,
            trim: Some(Box::new(trim)),
        });
    }
    if let Some(mut markers) = doc.footage_markers.get(&from).cloned() {
        markers.iter_mut().for_each(|m| m.id = Uuid::now_v7());
        ops.push(Op::SetFootageMarkers { id: to, markers });
    }
    if let Some(transcript) = doc.transcripts.get(&from).cloned() {
        ops.push(Op::EditTranscript {
            item: to,
            edit: Box::new(TranscriptEdit::Set(Some(transcript))),
        });
    }
    ops
}

pub fn layer_copy(layer: &lumit_core::model::Layer) -> Option<lumit_core::model::Layer> {
    layer_copy_keeping(layer, None)
}

pub fn layer_copy_keeping(
    layer: &lumit_core::model::Layer,
    effect: Option<Uuid>,
) -> Option<lumit_core::model::Layer> {
    let mut copy = layer_copy_as_tied(layer, effect)?;
    fresh_clip_ties(std::slice::from_mut(&mut copy), &mut ClipTies::new());
    Some(copy)
}

fn layer_copy_as_tied(
    layer: &lumit_core::model::Layer,
    effect: Option<Uuid>,
) -> Option<lumit_core::model::Layer> {
    let mut value = serde_json::to_value(layer).ok()?;
    refresh_ids(
        std::slice::from_mut(&mut value),
        std::iter::once(layer.id).chain(effect),
    );
    let mut copy: lumit_core::model::Layer = serde_json::from_value(value).ok()?;
    copy.id = Uuid::now_v7();
    let id = copy.id;
    repoint_effects(&mut copy, &[(layer.id, id)].into());
    Some(copy)
}

pub(crate) fn refresh_ids(values: &mut [serde_json::Value], keep: impl Iterator<Item = Uuid>) {
    use serde_json::Value;
    use std::collections::HashMap;

    fn collect(value: &Value, fresh: &mut HashMap<String, String>) {
        match value {
            Value::Object(fields) => {
                if let Some(Value::String(id)) = fields.get("id") {
                    if Uuid::try_parse(id).is_ok() {
                        fresh
                            .entry(id.clone())
                            .or_insert_with(|| Uuid::now_v7().to_string());
                    }
                }
                // A speaker is the same person in the copy, so a rename
                // reaches both.
                let kept = |(k, _): &(&String, &Value)| k.as_str() != "speakers";
                fields
                    .iter()
                    .filter(kept)
                    .for_each(|(_, v)| collect(v, fresh));
            }
            Value::Array(list) => list.iter().for_each(|v| collect(v, fresh)),
            _ => {}
        }
    }

    fn repoint(value: &mut Value, fresh: &HashMap<String, String>) {
        match value {
            Value::String(s) => {
                if let Some(id) = fresh.get(s.as_str()) {
                    s.clone_from(id);
                } else if let Some((name, socket)) = s.split_once('/') {
                    // A tie names a wire `kind:id/socket`, by the box it ends in.
                    let (kind, id) = name.split_once(':').unwrap_or(("", name));
                    if let Some(new) = fresh.get(id) {
                        *s = if kind.is_empty() {
                            format!("{new}/{socket}")
                        } else {
                            format!("{kind}:{new}/{socket}")
                        };
                    }
                }
            }
            Value::Object(fields) => {
                *fields = std::mem::take(fields)
                    .into_iter()
                    .map(|(k, mut v)| {
                        repoint(&mut v, fresh);
                        (fresh.get(&k).cloned().unwrap_or(k), v)
                    })
                    .collect();
            }
            Value::Array(list) => list.iter_mut().for_each(|v| repoint(v, fresh)),
            _ => {}
        }
    }

    let mut fresh = HashMap::new();
    values.iter().for_each(|v| collect(v, &mut fresh));
    for id in keep {
        fresh.remove(&id.to_string());
    }
    values.iter_mut().for_each(|v| repoint(v, &fresh));
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompSettings {
    /// A blank name on a new comp gets the next "Comp N".
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub frame_rate: lumit_core::time::FrameRate,
    pub duration: lumit_core::time::Duration,
    /// Scene-linear RGBA.
    pub background: [f32; 4],
    /// The master shutter's angle in degrees, and the fewest and most
    /// sub-frame samples a blurred layer is drawn at. The shutter's phase is
    /// left as it stands.
    pub shutter_angle: f64,
    pub motion_blur_samples: u32,
    pub motion_blur_limit: u32,
}

/// A comp's length for `seconds` at `rate`. A comp shorter than one frame has
/// nothing to show, so the floor is one frame at that rate.
pub fn comp_duration(
    rate: lumit_core::time::FrameRate,
    seconds: Rational,
) -> Option<lumit_core::time::Duration> {
    let floor = rate.frame_duration().ok()?;
    Some(lumit_core::time::Duration(seconds.max(floor.0)))
}

/// The name a comp made now would get if nobody typed one. `node_graph`
/// counts and names the node graphs; otherwise the comps. The two are counted
/// apart, so making a graph does not push the next comp's number along and
/// neither reads as the other's.
pub fn next_comp_name(doc: &lumit_core::model::Document, node_graph: bool) -> String {
    let existing = doc
        .items
        .iter()
        .filter(|i| match i {
            ProjectItem::Composition(c) => c.graph.is_some() == node_graph,
            _ => false,
        })
        .count();
    if node_graph {
        format!("Node graph {}", existing + 1)
    } else {
        format!("Comp {}", existing + 1)
    }
}

/// The ops that add a composition and file it, with the new comp's id.
/// Nothing is committed, so a caller can add to the batch.
pub fn new_comp_ops(
    doc: &lumit_core::model::Document,
    settings: CompSettings,
    graph: Option<lumit_core::comp_graph::CompGraph>,
) -> (Uuid, Vec<Op>) {
    use lumit_core::model::{Composition, MotionBlur};

    let name = if settings.name.trim().is_empty() {
        next_comp_name(doc, graph.is_some())
    } else {
        settings.name
    };

    let mut ops: Vec<Op> = Vec::new();
    let folder_id = match doc
        .auto_folders
        .compositions
        .filter(|id| doc.folder(*id).is_some())
    {
        Some(id) => id,
        None => {
            let id = Uuid::now_v7();
            ops.push(Op::AddItem {
                index: doc.items.len(),
                item: Box::new(ProjectItem::Folder(Folder {
                    id,
                    name: "Compositions".into(),
                    children: Vec::new(),
                    extra: serde_json::Map::new(),
                })),
            });
            ops.push(Op::SetAutoFolder {
                kind: AutoFolderKind::Compositions,
                folder: Some(id),
            });
            id
        }
    };

    let comp = Composition {
        graph,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name,
        width: settings.width.clamp(16, 16384),
        height: settings.height.clamp(16, 16384),
        frame_rate: settings.frame_rate,
        duration: settings.duration,
        // The dialog's own answers: the Background row and the
        // Motion blur section decide these at creation, and a settings
        // block that was never filled in carries the defaults anyway.
        background: LinearColour(settings.background),
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: MotionBlur {
            shutter_angle: settings.shutter_angle,
            samples: settings.motion_blur_samples.max(1),
            limit: settings.motion_blur_limit.max(1),
            ..MotionBlur::default()
        },
        extra: serde_json::Map::new(),
    };
    let comp_id = comp.id;

    // The comp's index has to account for any AddItem already queued ahead of
    // it in this same batch.
    let queued = ops
        .iter()
        .filter(|o| matches!(o, Op::AddItem { .. }))
        .count();
    ops.push(Op::AddItem {
        index: doc.items.len() + queued,
        item: Box::new(ProjectItem::Composition(comp.into())),
    });

    // The folder may have been created earlier in this same batch, so it is
    // absent from `doc` and its children start empty.
    let mut children = doc
        .folder(folder_id)
        .map(|f| f.children.clone())
        .unwrap_or_default();
    children.push(comp_id);
    ops.push(Op::SetFolderChildren {
        folder: folder_id,
        children,
    });

    (comp_id, ops)
}

/// The ops that give `comp` new settings, to be committed in order as one undo
/// step.
///
/// Dimensions are clamped to 16..=16384. The other settings go first, at the
/// size the frame has, so the step is named for the settings in the undo list.
/// Then a new frame size, which keeps the picture's middle in the middle: the
/// frame is cropped (or grown) evenly about its centre, which moves the layers
/// with it. Without this every layer stays where it was against the top-left
/// corner and a narrower comp shows them pushed to one side.
pub fn comp_settings_ops(comp: &lumit_core::model::Composition, settings: CompSettings) -> Vec<Op> {
    let motion_blur = lumit_core::model::MotionBlur {
        // The dialog does not ask whether the master switch is on, or what
        // the shutter's phase is; both are left exactly as they stand.
        shutter_angle: settings.shutter_angle,
        samples: settings.motion_blur_samples.max(1),
        limit: settings.motion_blur_limit.max(1),
        ..comp.motion_blur
    };
    let (width, height) = (
        settings.width.clamp(16, 16384),
        settings.height.clamp(16, 16384),
    );
    let mut ops = vec![Op::SetCompSettings {
        comp: comp.id,
        name: settings.name,
        width: comp.width,
        height: comp.height,
        frame_rate: settings.frame_rate,
        duration: settings.duration,
        background: LinearColour(settings.background),
    }];
    if (width, height) != (comp.width, comp.height) {
        ops.push(Op::CropCompToRegion {
            comp: comp.id,
            x: (f64::from(comp.width) - f64::from(width)) / 2.0,
            y: (f64::from(comp.height) - f64::from(height)) / 2.0,
            width,
            height,
        });
    }
    if motion_blur != comp.motion_blur {
        ops.push(Op::SetCompMotionBlur {
            comp: comp.id,
            motion_blur,
        });
    }
    ops
}

/// One key given on the composition's clock, moved onto the layer's own by
/// `offset`, the layer's `start_offset`. The engine keys every property in
/// layer time so a layer's animation travels with it, while people draw, edit
/// and write keys in comp time. `None` when the time overflows.
pub fn key_on_layer_clock(
    key: lumit_core::anim::Keyframe,
    offset: Rational,
) -> Option<lumit_core::anim::Keyframe> {
    Some(lumit_core::anim::Keyframe {
        time: key.time.checked_sub(offset).ok()?,
        ..key
    })
}

/// `keys` as a keyframed animation, or `None` when there are none or their
/// times are not strictly ascending. `anim::evaluate` walks the list assuming
/// it is sorted, so an unsorted one does not error, it silently evaluates
/// wrongly.
pub fn keyframed(keys: Vec<lumit_core::anim::Keyframe>) -> Option<lumit_core::anim::Animation> {
    if keys.is_empty() || keys.windows(2).any(|pair| pair[1].time <= pair[0].time) {
        return None;
    }
    Some(lumit_core::anim::Animation::Keyframed(keys))
}

/// The ops that put `animation` on one transform or camera property of
/// `layer` in `comp`: its animation, and beside it what an expression knows
/// about the property (its language, the value underneath, its seed) whenever
/// that changes. `language` is the expression's, when `animation` is one.
///
/// The note is worked out here and carried whole in the op, so undo puts
/// back the one that was there and a replayed journal writes the same seed.
pub fn transform_ops(
    comp: Uuid,
    layer: &Layer,
    prop: lumit_core::model::TransformProp,
    animation: lumit_core::anim::Animation,
    language: Option<lumit_core::expression::script::Language>,
) -> Vec<Op> {
    transform_ops_with_keys(comp, layer, prop, animation, language, None)
}

/// [`transform_ops`], with the keys to keep under an expression that was
/// already on the property (`None` leaves the ones it has).
pub fn transform_ops_with_keys(
    comp: Uuid,
    layer: &Layer,
    prop: lumit_core::model::TransformProp,
    animation: lumit_core::anim::Animation,
    language: Option<lumit_core::expression::script::Language>,
    keys: Option<Vec<lumit_core::anim::Keyframe>>,
) -> Vec<Op> {
    use lumit_core::expression::script::SLOT_KEY;

    let next = layer.prop(prop).map(|held| {
        let was_expression = matches!(held.animation, lumit_core::anim::Animation::Expression(_));
        let mut next = held.clone();
        next.set_animation(animation.clone());
        if let Some(language) = language {
            next.set_expression_language(language);
        }
        if let (true, Some(keys)) = (was_expression, &keys) {
            next.set_keys_under_expression(keys);
        }
        next
    });
    let mut ops = vec![Op::SetTransformProperty {
        comp,
        layer: layer.id,
        prop,
        animation: next.as_ref().map_or(animation, |n| n.animation.clone()),
    }];
    if let (Some(held), Some(mut next)) = (layer.prop(prop), next) {
        // A new expression on half of a point reads the whole point, as one
        // imported from After Effects does.
        if !held.extra.contains_key(SLOT_KEY) {
            lumit_core::expression::note_transform_point(layer, prop, &mut next);
        }
        let slot = next.extra.get(SLOT_KEY).cloned();
        if slot.as_ref() != held.extra.get(SLOT_KEY) {
            ops.push(Op::SetTransformExpressionSlot {
                comp,
                layer: layer.id,
                prop,
                slot,
            });
        }
    }
    // An old light's edge and falloff numbers mean the old curves. Edit one
    // and the light moves onto After Effects' curves in the same step, so
    // undo puts the old ones back.
    if let LayerKind::Light { light } = &layer.kind {
        use lumit_core::model::TransformProp as P;
        let shape = matches!(prop, P::ConeFeather | P::LightRadius | P::FalloffDistance);
        if light.legacy_shape && shape {
            ops.push(Op::SetLightSettings {
                comp,
                layer: layer.id,
                settings: lumit_core::model::LightSettings {
                    legacy_shape: false,
                    ..light.settings()
                },
            });
        }
    }
    ops
}

mod comp_settings;
mod layer_copies;
mod link_copies;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
