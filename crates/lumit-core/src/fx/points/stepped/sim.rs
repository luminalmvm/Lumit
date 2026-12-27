//! Particulate worked out step by step on the graphics card.
//!
//! The rows, births and what is hit are read here on the host, a frame at a
//! time, and the particles themselves only ever live on the card
//! (`lumit-render`'s `sim` and `fx_particulate_sim.wgsl`). A frame is the walk
//! from the layer's in point, as in [`super::stepped`]: kept states only make
//! it faster.

use super::burst_at;
use crate::fx::effects::particulate::{rows::STAY_BEHIND, stays, Particulate};
use crate::fx::points::{burst_base, Contact};
use crate::model::{Composition, Document, EffectInstance, EffectValue, Layer, LayerKind};

fn on(inst: &EffectInstance, id: &str) -> bool {
    matches!(inst.param(id), Some(EffectValue::Bool(true)))
}

#[must_use]
pub fn wanted(inst: &EffectInstance) -> bool {
    inst.effect.match_name == "particulate"
}

/// Rows that only change how particles are drawn or that a walk never reads,
/// so a change to them keeps every state and bake. A row not named here renames
/// the walk, which is the safe way round for a new one.
pub const LOOK_ROWS: &[&str] = &[
    "strand_count",
    "strand_radius",
    "strand_twist",
    "strand_turn",
    "strand_spread",
    "strand_width",
    "strand_taper_in",
    "strand_taper_out",
    "strand_start",
    "strand_end",
    "strand_offset",
    "strand_stagger",
    "strand_brightness",
    "strand_seed",
    "strand_start_colour",
    "strand_end_colour",
    "size",
    "size_jitter",
    "size_over_life",
    "opacity_over_life",
    "colour",
    "end_colour",
    "colour_over_life",
    "rotation",
    "rotation_jitter",
    "spin",
    "align_to_motion",
    "size_by",
    "opacity_by",
    "colour_by",
    "speed_min",
    "speed_max",
    "spark_size",
    "mode",
    "feather",
    "sprite_layer",
    "sprite_shape",
    "sprite_star_points",
    "sprite_time",
    "sprite_frame",
    "streak_length",
    "particle_blend",
    "mix",
    "density_layer",
    "density_layer_placement",
    "persistence",
    "show_flow",
    "flow_length",
    "flow_lines",
    "zoom",
    "turn",
    "depth_of_field",
    "lens_f_stop",
    "lens_focus",
    "disc_blades",
    "disc_rotation",
    "disc_roundness",
    "disc_squeeze",
    "disc_cat_eye",
    "disc_rim",
    "disc_rings",
    "disc_fringe",
    "disc_swirl",
    "display",
    "birth_colour",
    "second_colour",
    "third_colour",
    "death_colour",
    "second_colour_at",
    "third_colour_at",
    "brightness",
    "hot_centre",
    "white_hot",
    "glow",
    "glow_size",
    "own_fade",
    "light_x",
    "light_y",
    "light_z",
    "flame_tint",
    "tint_amount",
    "lit_share",
    "speed_tint_amount",
    "slow_colour",
    "fast_colour",
    "speed_brightness",
    "slow_speed",
    "fast_speed",
    "overall_colours",
    "overall_hue",
    "overall_brightness",
    "overall_particle_size",
    "particle_size",
    "particle_edge",
    "particle_feather",
    "size_at_birth",
    "size_at_death",
    "fade_in_time",
    "fade_out_time",
    "ribbon_brightness",
    "ribbon_breadth",
    "ribbon_narrowing",
    "ragged_fade",
    "ragged_fade_size",
    "ragged_fade_start",
    "forward_scatter",
    "grey_spread",
    "lamp_tint",
    "composition_lights",
    "self_shadowing",
    "sheen",
    "sheen_focus",
    "beam_width",
    "beam_edge",
    "beam_streaks",
    "beam_lamp",
    "beam_offset_x",
    "beam_offset_y",
    "beam_offset_z",
    "floor_glow",
    "floor_albedo",
    "floor_glow_size",
    "floor_glow_softness",
    "floor_glow_smoothing",
    "layer_glow",
    "reflections",
    "reflect_in",
    "reflection_strength",
    "fresnel",
    "reflection_falloff",
    "mirror_blur",
    "mirror_streaks",
    "mirror_haze",
    "surface",
    "puddles",
    "surface_size",
    "surface_sets",
    "invert_surface",
    "surface_black",
    "surface_white",
    "surface_in_floor_glow",
    "show_layer",
    "wear_softness",
    "blur_quality",
    "real_time_blur",
    "early_flash",
    "flake",
    "layer_colour",
    "arc_brightness",
    "arc_temperature",
    "arc_core_width",
    "arc_glow_width",
    "arc_glow_light",
    "arc_glow_colour",
    "arc_branch_glow",
    "arc_motion_blur",
];

fn seen_solid(l: &Layer) -> bool {
    let instead = |e: &EffectInstance| {
        wanted(e)
            && crate::fx::effects::particulate::rows::is_scene(e)
            && !on(e, "composite_on_original")
    };
    crate::fx::effects::smoke::on_layer(l).is_none()
        && crate::fx::effects::cloud::on_layer(l).is_none()
        && (!l.switches.fx || !l.effects.iter().any(instead))
}

pub fn hit_layers<'a>(
    comp: &'a Composition,
    inst: &EffectInstance,
    owner: uuid::Uuid,
) -> impl Iterator<Item = &'a Layer> {
    let (with, all) = if wanted(inst) {
        ("physical_collide_with", "physical_collide_all")
    } else {
        ("collide_with", "collide_all")
    };
    let named = inst.layer_ref(with);
    let every = on(inst, all);
    let from =
        ["physical_emitter_layer", "emitter_layer", "emit_layer"].map(|id| inst.layer_ref(id));
    comp.layers.iter().filter(move |l| {
        l.id != owner
            && (Some(l.id) == named
                || every
                    && l.switches.three_d
                    && l.switches.visible
                    && !from.contains(&Some(l.id))
                    && seen_solid(l)
                    && !matches!(
                        l.kind,
                        LayerKind::Camera { .. }
                            | LayerKind::Light { .. }
                            | LayerKind::Null
                            | LayerKind::Adjustment
                    ))
    })
}

/// Everything a layer's place is read from, and nothing else about it, so a
/// rename or a label colour keeps the walk.
#[must_use]
pub(crate) fn feed_place(
    comp: &Composition,
    owner: &Layer,
    l: &Layer,
    h: &mut blake3::Hasher,
) -> bool {
    crate::group::retime::feed_beyond(comp, owner.id, l.id, h);
    h.update(&[u8::from(l.switches.three_d), u8::from(l.switches.visible)]);
    crate::feed_json::feed_json(h, &l.transform);
    crate::feed_json::feed_json(h, &l.start_offset);
    for id in crate::model::layer_parent_chain(comp, l.id) {
        if let Some(parent) = comp.layers.iter().find(|p| p.id == id) {
            // A parent is placed in 3D by its switch, and a camera or a light
            // by its aim too.
            h.update(&[u8::from(parent.switches.three_d)]);
            if matches!(
                parent.kind,
                LayerKind::Camera { .. } | LayerKind::Light { .. }
            ) {
                crate::feed_json::feed_json(h, &parent.kind);
            }
            crate::feed_json::feed_json(h, &parent.transform);
            crate::feed_json::feed_json(h, &parent.start_offset);
        }
    }
    stays::expressed(comp, l)
}

#[must_use]
pub(crate) fn feed_shape(doc: &Document, l: &Layer, h: &mut blake3::Hasher) -> bool {
    crate::feed_json::feed_json(h, &l.masks);
    let geometry = crate::extrude::kept(l);
    if !geometry.is_empty() {
        crate::feed_json::feed_json(h, geometry);
    }
    match &l.kind {
        LayerKind::Model { item, settings } => {
            crate::feed_json::feed_json(h, settings);
            if let Some(crate::model::ProjectItem::Footage(f)) = doc.item(*item) {
                match &f.media.fingerprint {
                    Some(print) => {
                        crate::feed_json::feed_json(h, print);
                    }
                    None => {
                        h.update(f.media.relative_path.as_bytes());
                    }
                }
            }
        }
        LayerKind::Solid { def } => {
            if let Some(solid) = doc.solid(*def) {
                h.update(&solid.width.to_le_bytes());
                h.update(&solid.height.to_le_bytes());
            }
        }
        other => {
            crate::feed_json::feed_json(h, other);
        }
    }
    crate::expression::content::expressed(&(&l.masks, geometry, &l.kind))
}

/// Whether a row of `e` not in `skip` is an expression, or `e` is the
/// Expression box.
fn has_expression(e: &EffectInstance, skip: &[&str]) -> bool {
    let expressed =
        |p: &crate::anim::Property| matches!(p.animation, crate::anim::Animation::Expression(_));
    e.effect.match_name == "expression"
        || e.params
            .iter()
            .filter(|p| !skip.contains(&p.id.as_str()))
            .any(|p| match &p.value {
                EffectValue::Float(f) => expressed(f),
                EffectValue::Point(x, y) => expressed(x) || expressed(y),
                EffectValue::Colour(c) => c.iter().any(expressed),
                _ => false,
            })
}

pub(crate) fn feed_beats(comp: &Composition, h: &mut blake3::Hasher) {
    let typed = comp.beat_grid.is_some_and(|g| g.by_hand);
    let mut nodes = comp.layers.iter().flat_map(|l| l.graph.nodes.iter());
    if typed && nodes.any(|e| e.effect.match_name == crate::fx::drivers::beat_trigger::MATCH_NAME) {
        h.update(b"beats/");
        for beat in &crate::fx::markers::MarkerContext::for_comp(comp).beats {
            h.update(&beat.to_le_bytes());
        }
    }
}

/// Every layer, when an expression the walk reads could read one, or a node
/// that names a layer, such as Measure: this one by its place and its other
/// effects, the rest whole. They are read at each frame, so a key moved on
/// another layer changes every frame after it.
pub(crate) fn feed_expressed(
    (doc, comp): (&Document, &Composition),
    layer: &Layer,
    inst: &EffectInstance,
    (look, placed): (&[&str], bool),
    h: &mut blake3::Hasher,
) {
    feed_beats(comp, h);
    let above = layer.effects.iter().take_while(|e| e.id != inst.id);
    let names_layer = |e: &EffectInstance| {
        e.params
            .iter()
            .any(|p| matches!(p.value, EffectValue::Layer(Some(_))))
    };
    let reads = placed
        || has_expression(inst, look)
        || layer.graph.nodes.iter().any(names_layer)
        || layer
            .graph
            .nodes
            .iter()
            .chain(above)
            .any(|e| has_expression(e, &[]));
    if !reads {
        return;
    }
    for l in comp.layers.iter().filter(|l| l.id != layer.id) {
        crate::feed_json::feed_json(h, l);
        crate::group::retime::feed_beyond(comp, layer.id, l.id, h);
    }
    let _ = feed_place(comp, layer, layer, h);
    for e in layer.effects.iter().filter(|e| e.id != inst.id) {
        crate::feed_json::feed_json(h, e);
    }
    let text = serde_json::to_vec(&comp.layers).unwrap_or_default();
    if text.windows(5).any(|w| w == b"comp(") {
        for item in &doc.items {
            if let crate::model::ProjectItem::Composition(other) = item {
                crate::feed_json::feed_json(h, &other.layers);
            }
        }
    }
}

#[must_use]
pub fn fills_view(inst: &EffectInstance) -> bool {
    const WHOLE_VIEW: u32 = crate::fx::phys::emit_plan::WHOLE_VIEW;
    matches!(
        inst.param("emitter_shape"),
        Some(EffectValue::Choice(WHOLE_VIEW))
    )
}

#[must_use]
pub fn follows_camera(layer: &Layer, inst: &EffectInstance) -> bool {
    fills_view(inst)
        && layer.switches.three_d
        && crate::fx::effects::particulate::rows::is_scene(inst)
}

#[must_use]
pub fn fills_room(layer: &Layer, inst: &EffectInstance) -> bool {
    fills_view(inst) && !follows_camera(layer, inst) && crate::fx::room::wanted(layer)
}

fn feed_view(
    comp: &Composition,
    layer: &Layer,
    inst: &EffectInstance,
    h: &mut blake3::Hasher,
) -> bool {
    let through_camera = follows_camera(layer, inst);
    let in_room = fills_room(layer, inst);
    h.update(b"view 2/");
    h.update(&[u8::from(in_room)]);
    if !through_camera && !in_room {
        return false;
    }
    let mut expressed = feed_place(comp, layer, layer, h);
    for l in comp.layers.iter().filter(|_| through_camera) {
        let LayerKind::Camera { zoom, options, .. } = &l.kind else {
            continue;
        };
        crate::feed_json::feed_json(h, l);
        let mut rows = options.point_of_interest.iter().chain([zoom]);
        expressed |= feed_place(comp, layer, l, h)
            || rows.any(|p| matches!(p.animation, crate::anim::Animation::Expression(_)));
    }
    expressed
}

/// Everything a simulation reads, as one name: its kept states and its bake are
/// found by it. What only changes how it looks is left out, so a change to Size
/// or Colour draws again rather than walking again.
#[must_use]
pub fn definition(
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
    inst: &EffectInstance,
) -> [u8; 32] {
    use crate::graph::{InputRef, NodeRef};
    let mut h = blake3::Hasher::new_derive_key("lumit card walk 2");
    h.update(&comp.width.to_le_bytes());
    h.update(&comp.height.to_le_bytes());
    crate::feed_json::feed_json(&mut h, &comp.frame_rate);
    let stays = stays::stays(layer, inst);
    let on_grid = matches!(
        inst.param("emitter_shape"),
        Some(EffectValue::Choice(crate::fx::phys::emit_plan::GRID))
    );
    for p in inst
        .params
        .iter()
        .filter(|p| !LOOK_ROWS.contains(&p.id.as_str()))
        .filter(|p| on_grid || !p.id.starts_with("grid_"))
        .filter(|p| crate::fx::effects::particulate::convert::rule(&p.id).is_none())
        .filter(|p| p.id != STAY_BEHIND || stays)
    {
        crate::feed_json::feed_json(&mut h, p);
    }
    // A wire into a look row keeps the walk too. The rest name the whole graph
    // and what feeds it from above.
    let wired = layer.graph.edges.iter().any(|e| {
        matches!(&e.to, InputRef::Param { node: NodeRef::Effect(n), port }
            if *n == inst.id && !LOOK_ROWS.contains(&port.as_str()))
    });
    if wired {
        crate::feed_json::feed_json(&mut h, &layer.graph);
        for above in layer.effects.iter().take_while(|e| e.id != inst.id) {
            crate::feed_json::feed_json(&mut h, above);
        }
    }
    let mut placed = fills_view(inst) && feed_view(comp, layer, inst, &mut h);
    placed |= feed_shape(doc, layer, &mut h);
    crate::feed_json::feed_json(&mut h, &layer.start_offset);
    let hits_any = on(inst, "floor_on")
        || on(inst, "physical_collide_all")
        || inst.layer_ref("physical_collide_with").is_some();
    let named = |id| {
        let id = inst.layer_ref(id)?;
        comp.layers.iter().find(|l| l.id == id)
    };
    let path = named("motion_path_layer");
    if let Some(source) = path {
        placed |= feed_place(comp, layer, source, &mut h);
    }
    if let Some(surface) = named("hug_surface") {
        placed |= feed_shape(doc, surface, &mut h);
        placed |= feed_place(comp, layer, surface, &mut h);
    }
    if hits_any || path.is_some() || stays {
        placed |= feed_place(comp, layer, layer, &mut h);
    }
    for l in hit_layers(comp, inst, layer.id) {
        placed |= feed_shape(doc, l, &mut h);
        placed |= feed_place(comp, layer, l, &mut h);
    }
    placed |= crate::fx::effects::force::feed(comp, layer, inst, &mut h);
    if let Some(l) = named("physical_emitter_layer") {
        placed |= feed_shape(doc, l, &mut h);
        placed |= feed_place(comp, layer, l, &mut h);
    }
    feed_expressed((doc, comp), layer, inst, (LOOK_ROWS, placed), &mut h);
    *h.finalize().as_bytes()
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Ledger {
    /// The frame, from the layer's in point.
    pub frame: i64,
    /// The part of a birth the steady flow owes, as the scan carries it.
    pub carry: f64,
    /// Steady births so far: the next one's index.
    pub births: u64,
    /// Whether Trigger was over a half on this frame.
    pub high: bool,
    pub life: f64,
    pub turns: f64,
}

/// One frame's steady births: `n` of them from index `first`, spread through
/// `dt` seconds, of which only the last `cap` could survive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Steady {
    pub first: u64,
    pub n: u32,
    pub from: u32,
    pub dt: f64,
}

impl Steady {
    /// When birth `j` happens, seconds into the frame.
    #[must_use]
    pub fn off(&self, j: u32) -> f64 {
        (f64::from(j) + 0.5) * self.dt / f64::from(self.n.max(1))
    }

    /// The births from `a` to `b` seconds into the frame, as `first..last`.
    #[must_use]
    pub fn between(&self, a: f64, b: f64) -> (u32, u32) {
        let at = |s: f64| {
            let n = f64::from(self.n);
            ((s / self.dt * n - 0.5).ceil().clamp(0.0, n) as u32).max(self.from)
        };
        (at(a), at(b))
    }
}

impl Ledger {
    #[must_use]
    pub fn steady(&self, rate: f32, dt: f64, cap: u32) -> Steady {
        let rate = f64::from(rate);
        let rate = if rate.is_finite() { rate.max(0.0) } else { 0.0 };
        let n = (self.carry + rate * dt)
            .floor()
            .clamp(0.0, f64::from(u32::MAX)) as u32;
        Steady {
            first: self.births,
            n,
            from: n.saturating_sub(cap),
            dt,
        }
    }

    pub fn advance(&mut self, rate: f32, steady: &Steady) {
        let rate = f64::from(rate);
        let rate = if rate.is_finite() { rate.max(0.0) } else { 0.0 };
        self.carry = (self.carry + rate * steady.dt - f64::from(steady.n)).max(0.0);
        self.births += u64::from(steady.n);
        self.frame += 1;
    }

    pub fn burst(&mut self, rows: &Particulate) -> (u64, u32) {
        let n = burst_at(rows, self.frame, &mut self.high);
        (burst_base(self.frame), n)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Physics {
    pub steps: u32,
    /// The field's middle, and how far it reaches.
    pub field: [f32; 4],
    pub attractor: f32,
    pub vortex: f32,
    /// 0 x, 1 y, 2 z.
    pub axis: u32,
    pub sphere: f32,
    /// The [`Contact`] code, and how much speed is kept off and along a surface.
    pub contact: u32,
    pub keep: f32,
    pub slip: f32,
    /// Sparks a death or a hit throws, or each second of flight.
    pub sparks: f32,
    pub spark_speed: f32,
    pub spark_life: f32,
    /// A share of the parent's speed a spark starts with.
    pub spark_inherit: f32,
    /// 0 death, 1 bounce, 2 flight.
    pub sparks_from: u32,
    /// A spark's size, as a share of its parent's.
    pub spark_size: f32,
    /// How far off another particle still counts as a neighbour, nought for no
    /// flock, and how strongly a particle steers each of the three ways.
    pub flock_radius: f32,
    pub apart: f32,
    pub along: f32,
    pub together: f32,
}

/// `rows` reduced to what a step reads. Nought for anything not a number.
#[must_use]
pub fn physics(rows: &Particulate) -> Physics {
    let real = |v: f32| if v.is_finite() { v } else { 0.0 };
    let share = |v: f32| (real(v) / 100.0).clamp(0.0, 1.0);
    let (apart, along, together) = (
        share(rows.motion.separation),
        share(rows.motion.alignment),
        share(rows.motion.cohesion),
    );
    let radius = real(rows.motion.flock_radius).max(0.0);
    Physics {
        steps: rows.sub_steps.clamp(1, 8) as u32,
        field: [
            real(rows.motion.field_x),
            real(rows.motion.field_y),
            real(rows.motion.field_z),
            real(rows.motion.field_radius).max(1.0),
        ],
        attractor: real(rows.motion.attractor),
        vortex: real(rows.motion.vortex),
        axis: rows.motion.vortex_axis.min(2),
        sphere: real(rows.motion.sphere).max(0.0),
        contact: Contact::from_code(rows.motion.on_contact) as u32,
        keep: (real(rows.motion.bounciness) / 100.0).clamp(0.0, 1.0),
        slip: 1.0 - (real(rows.motion.friction) / 100.0).clamp(0.0, 1.0),
        sparks: real(rows.motion.sparks).clamp(0.0, 1000.0),
        spark_speed: real(rows.motion.spark_speed).max(0.0),
        spark_life: real(rows.motion.spark_life).max(0.0),
        spark_inherit: (real(rows.motion.spark_inherit) / 100.0).clamp(0.0, 1.0),
        sparks_from: rows.motion.sparks_from.min(2),
        spark_size: (real(rows.motion.spark_size) / 100.0).max(0.0),
        flock_radius: if apart + along + together > 0.0 {
            radius
        } else {
            0.0
        },
        apart,
        along,
        together,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn comp() -> Composition {
        use crate::time::{Duration, FrameRate, Rational};
        Composition {
            graph: None,
            master_volume_db: 0.0,
            master_keys: None,
            master_automation: Default::default(),
            loudness_target: None,
            lighting: Default::default(),
            blending: Default::default(),
            sound_mix: false,
            groups: Vec::new(),
            beat_grid: None,
            id: uuid::Uuid::now_v7(),
            name: "Sim".into(),
            width: 1920,
            height: 1080,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(30, 1).unwrap()),
            background: crate::model::LinearColour::BLACK,
            work_area: None,
            layers: Vec::new(),
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        }
    }

    #[test]
    fn a_frame_of_births_is_cut_into_steps_without_a_gap() {
        for (rate, steps) in [(5.0, 2u32), (1000.0, 3), (60_000.0, 8), (1.0, 1)] {
            let dt = 1.0 / 30.0;
            let mut l = Ledger::default();
            let (mut made, mut owed) = (0u64, 0.0f64);
            for _ in 0..60 {
                let s = l.steady(rate, dt, u32::MAX);
                let mut next = 0;
                for k in 0..steps {
                    let h = dt / f64::from(steps);
                    let (a, b) = s.between(f64::from(k) * h, f64::from(k + 1) * h);
                    assert_eq!(a, next, "no gap between steps");
                    next = b;
                    made += u64::from(b - a);
                }
                assert_eq!(next, s.n, "every birth of the frame is made");
                owed += f64::from(rate) * dt;
                l.advance(rate, &s);
                assert_eq!(l.births, made);
            }
            assert!((owed - made as f64).abs() < 1.001);
        }
    }

    #[test]
    fn only_the_newest_births_are_made_past_the_cap() {
        let l = Ledger::default();
        let s = l.steady(30_000.0, 1.0 / 30.0, 100);
        assert_eq!((s.n, s.from), (1000, 900));
        assert_eq!(s.between(0.0, 1.0 / 30.0), (900, 1000));
        assert!(s.off(1) > s.off(0));
    }

    #[test]
    fn rows_are_reduced_for_a_step() {
        use crate::fx::params::Params;
        let mut e = crate::fx::builtins::instantiate("particulate").unwrap();
        let mut set = |id: &str, v: EffectValue| {
            e.params.iter_mut().find(|p| p.id == id).unwrap().value = v;
        };
        let fixed = |v: f64| EffectValue::Float(crate::anim::Property::fixed(v));
        set("simulate", EffectValue::Bool(true));
        set("sub_steps", fixed(40.0));
        set("attractor", fixed(50.0));
        set("bounciness", fixed(250.0));
        set("spark_size", fixed(25.0));
        let bag = crate::fx::tests::resolve_bag(
            std::slice::from_ref(&e),
            0.0,
            1000.0,
            1.0,
            &crate::fx::markers::MarkerContext::NONE,
        );
        let mut rows =
            <Particulate as crate::fx::registry::EffectMetadata>::read(Params::new(&bag));
        let p = physics(&rows);
        assert_eq!(p.steps, 8);
        assert_eq!(p.attractor, 50.0);
        assert_eq!(p.keep, 1.0);
        assert_eq!(p.spark_size, 0.25);
        rows.motion.attractor = f32::NAN;
        assert_eq!(physics(&rows).attractor, 0.0);
    }

    #[test]
    fn the_floor_is_a_surface_seen_from_the_layer() {
        use super::super::collider::Collider;
        use crate::model::{Document, LayerKind};
        use crate::time::Rational;
        let layer = crate::edits::base_layer(
            "Particles".into(),
            LayerKind::Null,
            Rational::new(1, 1).unwrap(),
            Default::default(),
        );
        let mut comp = comp();
        comp.layers = vec![layer.clone()];
        let id = comp.id;
        let mut doc = Document::new();
        doc.items
            .push(crate::model::ProjectItem::Composition(comp.clone().into()));
        let context = crate::expression::ExpressionContext {
            document: std::sync::Arc::new(doc.clone()),
            comp: Some(id),
            layer: Some(layer.id),
            comp_time: 0.0,
            current_depth: 0,
            inputs: None,
        };
        let floor = Collider::ground(&comp, &layer, 0.0, &context, 700.0);
        assert!(floor.is_surface() && floor.edges().is_empty());
        let back = floor.from_layer();
        let above = back.point((0.0, 600.0, 0.0));
        let below = back.point((0.0, 800.0, 0.0));
        assert!(above.2 > 0.0 && below.2 < 0.0, "{above:?} {below:?}");
        let there = floor.to_layer().point(above);
        assert!((there.1 - 600.0).abs() < 1e-6);
        let mut e = crate::fx::builtins::instantiate("particulate").unwrap();
        e.params
            .iter_mut()
            .find(|p| p.id == "physical_collide_all")
            .unwrap()
            .value = EffectValue::Bool(true);
        let named = super::super::definition(&doc, &comp, &layer, &e, None);
        let mut moved = comp.clone();
        let mut other = layer.clone();
        other.id = uuid::Uuid::now_v7();
        other.kind = LayerKind::Solid {
            def: uuid::Uuid::now_v7(),
        };
        other.switches.three_d = true;
        moved.layers.push(other);
        assert_ne!(
            named,
            super::super::definition(&doc, &moved, &layer, &e, None)
        );
    }

    #[test]
    fn simulation_and_collisions_need_no_engine_switch() {
        use crate::fx::enabled::param_enabled;
        let mut e = crate::fx::builtins::instantiate("particulate").unwrap();
        assert!(wanted(&e));
        assert!(param_enabled(&e, "bake"));
        assert!(param_enabled(&e, "physical_collide_with"));
        assert!(!param_enabled(&e, "physical_on_contact"));
        e.params
            .iter_mut()
            .find(|p| p.id == "floor_on")
            .unwrap()
            .value = EffectValue::Bool(true);
        assert!(param_enabled(&e, "physical_on_contact"));
        e.params
            .iter_mut()
            .find(|p| p.id == "emitter_shape")
            .unwrap()
            .value = EffectValue::Choice(5);
        assert!(!param_enabled(&e, "bake"));
    }

    #[test]
    fn looks_keep_the_walk_and_physics_rename_it() {
        let mut e = crate::fx::builtins::instantiate("particulate").unwrap();
        for id in LOOK_ROWS {
            assert!(e.params.iter().any(|p| p.id == *id), "no row {id}");
        }
        let simulate = e.params.iter_mut().find(|p| p.id == "simulate").unwrap();
        simulate.value = EffectValue::Bool(true);
        let layer = crate::edits::base_layer(
            "Particles".into(),
            LayerKind::Null,
            crate::time::Rational::new(1, 1).unwrap(),
            Default::default(),
        );
        let mut comp = comp();
        comp.layers = vec![layer.clone()];
        let doc = Document::new();
        let name = |comp: &Composition, e: &EffectInstance, l: &Layer| {
            super::super::definition(&doc, comp, l, e, None)
        };
        let walk = name(&comp, &e, &layer);
        let set = |e: &EffectInstance, id: &str, v: f64| {
            let mut e = e.clone();
            e.params.iter_mut().find(|p| p.id == id).unwrap().value =
                EffectValue::Float(crate::anim::Property::fixed(v));
            e
        };
        assert_eq!(walk, name(&comp, &set(&e, "size", 9.0), &layer));
        assert_eq!(walk, name(&comp, &set(&e, "mix", 50.0), &layer));
        assert_ne!(walk, name(&comp, &set(&e, "motion_gravity", 9.0), &layer));
        let mut placed = e.clone();
        placed
            .params
            .iter_mut()
            .find(|p| p.id == "in_scene")
            .unwrap()
            .value = EffectValue::Bool(true);
        assert_ne!(walk, name(&comp, &placed, &layer));
        let own = name(&comp, &e, &layer);
        assert_eq!(own, name(&comp, &set(&e, "brightness", 3.0), &layer));
        assert_ne!(own, name(&comp, &set(&e, "temperature", 3000.0), &layer));
        assert_ne!(own, name(&comp, &set(&e, "tumble_rate", 9.0), &layer));
        let mut taller = comp.clone();
        taller.height += 1;
        assert_ne!(walk, name(&taller, &e, &layer));
        let mut moved = layer.clone();
        moved.transform.position_x = crate::anim::Property::fixed(400.0);
        assert_eq!(walk, name(&comp, &e, &moved));
        // Another layer is not read until an expression could read it, and then
        // a key moved there renames the walk.
        let mut other = layer.clone();
        other.id = uuid::Uuid::now_v7();
        let mut with = comp.clone();
        with.layers.push(other.clone());
        let mut shifted = with.clone();
        shifted.layers[1].transform.position_x = crate::anim::Property::fixed(400.0);
        assert_eq!(name(&with, &e, &layer), name(&shifted, &e, &layer));
        let mut expressed = e.clone();
        let row = expressed
            .params
            .iter_mut()
            .find(|p| p.id == "position_x")
            .unwrap();
        let EffectValue::Float(f) = &mut row.value else {
            panic!("position_x is a number");
        };
        f.set_animation(crate::anim::Animation::Expression("0".into()));
        assert_ne!(
            name(&with, &expressed, &layer),
            name(&shifted, &expressed, &layer)
        );
    }
}
