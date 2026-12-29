use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use lumit_core::group::retime::{GroupClocks, Moment, On};
use lumit_core::model::{Composition, Document, EffectInstance, Layer};
use lumit_core::time::Rational;
use uuid::Uuid;

use super::{below_draws_cloned, comp_walk, Probe, Walk};
use crate::cache::NestedKeyer;
use crate::decode::CompLayerPixels;
use crate::draw::{DofInputDraw, LayerInputDraw, NestedInputDraw};

pub(super) fn below_picture(
    doc: &Arc<Document>,
    comp: &Composition,
    idx: usize,
    (t, frame_t): (f64, f64),
    frame_pixels: &HashMap<Uuid, &CompLayerPixels>,
    visited: &[Uuid],
    (clone, on, magnified, sampled): ((u32, u32), Option<On>, f32, bool),
) -> DofInputDraw {
    let below = comp.layers.get(idx + 1..).unwrap_or(&[]);
    let (draws, camera) = below_draws_cloned(
        doc,
        comp,
        below,
        t,
        frame_t,
        None,
        frame_pixels,
        &mut visited.to_vec(),
        (clone, on, magnified),
        None,
        sampled,
    );
    picture_of(comp, draws, camera, t)
}

pub(super) fn picture_of(
    comp: &Composition,
    draws: Vec<crate::draw::CompLayerDraw>,
    camera: Option<lumit_core::model::CameraPose>,
    t: f64,
) -> DofInputDraw {
    DofInputDraw {
        rgba: Default::default(),
        resident: None,
        tex_w: comp.width,
        tex_h: comp.height,
        format: lumit_media::decode::PixelFormat::Srgb8,
        fx: Default::default(),
        colour_tables: Vec::new(),
        flare_lens_files: Vec::new(),
        roto_mattes: Vec::new(),
        planes: Vec::new(),
        nested: Some(Box::new(NestedInputDraw {
            width: comp.width,
            height: comp.height,
            background: [0.0, 0.0, 0.0, 0.0],
            draws: Arc::new(draws),
            camera,
            key: None,
            px_per_metre: comp.px_per_metre(t),
            read: None,
            trace_layers: false,
            paint: Vec::new(),
            paint_time: 0.0,
            mask_cov: None,
        })),
        colour_space: None,
        natural: [comp.width as f32, comp.height as f32],
        graph_fx: Vec::new(),
        place: None,
        points_schedules: Vec::new(),
        mask_paths: Vec::new(),
        dof_inputs: Vec::new(),
        mattes: Vec::new(),
        moment: false,
    }
}

#[derive(Clone, Copy)]
pub(super) struct For {
    pub(super) clone: (u32, u32),
    pub(super) rebuild: bool,
    pub(super) sampled: bool,
    pub(super) on: Option<On>,
    pub(super) magnified: f32,
    pub(super) host: Option<super::room::Host>,
    pub(super) strips: u8,
}

impl For {
    pub(super) fn of(walk: &Walk<'_>) -> Self {
        Self {
            clone: walk.clone,
            rebuild: walk.rebuild,
            sampled: walk.sampled,
            on: walk.on,
            magnified: walk.magnified,
            host: None,
            strips: walk.strips,
        }
    }

    pub(super) fn walk(self, at: &Moment, frame_t: f64) -> Walk<'static> {
        Walk {
            clone: self.clone,
            rebuild: self.rebuild,
            sampled: self.sampled,
            shifted: *at != Moment::plain(frame_t) || self.on.is_some(),
            on: at.on.or(self.on),
            magnified: self.magnified,
            apart: true,
            host: self.host,
            strips: self.strips,
            ..Walk::PLAIN
        }
    }
}

/// Effect `effect`'s layer row `row` as a picture at `at`, made by walking the
/// comp again at that moment. `frame_t` is the frame's own comp time.
pub(super) fn picture_at(
    doc: &Arc<Document>,
    comp: &Composition,
    (at, frame_t): (Moment, f64),
    frame_pixels: &HashMap<Uuid, &CompLayerPixels>,
    (visited, keys): (&[Uuid], Option<&dyn NestedKeyer>),
    by: For,
    (effect, row): (&EffectInstance, &str),
) -> Option<DofInputDraw> {
    let mut probe = Probe::Picture {
        effect,
        row,
        found: None,
    };
    comp_walk(
        doc,
        &GroupClocks::new(comp).on_clock(comp, at.on),
        at.time,
        frame_t,
        frame_pixels,
        &mut visited.to_vec(),
        keys,
        true,
        by.walk(&at, frame_t),
        Some(&mut probe),
    );
    match probe {
        Probe::Picture { found, .. } => found,
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sprite_pictures(
    doc: &Arc<Document>,
    comp: &Composition,
    (t, frame_t): (f64, f64),
    frame_pixels: &HashMap<Uuid, &CompLayerPixels>,
    (visited, keys): (&[Uuid], Option<&dyn NestedKeyer>),
    by: For,
    (owner, e): (Uuid, &EffectInstance),
    list: &mut Vec<LayerInputDraw>,
) {
    use lumit_core::fx::effects::particulate::{sprite_time, Particulate};
    use lumit_core::fx::registry::EffectMetadata;
    let clocks = GroupClocks::new(comp);
    let host = comp.layers.iter().find(|l| l.id == owner);
    let lt = host.map_or(t, |l| clocks.local_time(l, t));
    let _on = host.and_then(|l| lumit_core::expression::OnLayer::of(l, lt));
    let whole = doc.comp(comp.id).unwrap_or(comp);
    let frame = by.on.map_or(frame_t, |on| on.frame);
    let Some(plan) = sprite_time::planned(e, whole, &clocks, (t, frame), lt) else {
        return;
    };
    let (now, on) = (plan.now, plan.on);
    let row = "sprite_layer";
    let picture = |time: f64| {
        picture_at(
            doc,
            comp,
            (Moment { time, on }, frame_t),
            frame_pixels,
            (visited, keys),
            by,
            (e, row),
        )
        .map_or(LayerInputDraw::Absent, LayerInputDraw::Layer)
    };
    let mut times = plan.times.iter().copied();
    let first = times.next().filter(|at| at.to_bits() != now.to_bits());
    let at = <Particulate as EffectMetadata>::SCHEMA
        .layer_inputs()
        .position(|r| r == row);
    if let (Some(first), Some(slot)) = (first, at.and_then(|at| list.get_mut(at))) {
        *slot = picture(first);
    }
    list.extend(times.map(picture));
}

pub(super) fn plain_input(
    doc: &Document,
    layer: &lumit_core::model::Layer,
    lt: f64,
    ((rgba, tex_w, tex_h, natural, format), resident): super::decoded::Input,
) -> DofInputDraw {
    DofInputDraw {
        rgba,
        resident,
        tex_w,
        tex_h,
        format,
        fx: Default::default(),
        colour_tables: Default::default(),
        flare_lens_files: Vec::new(),
        roto_mattes: Vec::new(),
        planes: Vec::new(),
        nested: None,
        colour_space: crate::colour::footage_colour_space(doc, &layer.kind, lt),
        natural: [natural.0, natural.1],
        graph_fx: Vec::new(),
        place: None,
        points_schedules: Vec::new(),
        mask_paths: Vec::new(),
        dof_inputs: Vec::new(),
        mattes: Vec::new(),
        moment: false,
    }
}

/// A scene pass of Model layer `layer` alone, seen through the comp's camera:
/// the layer walked with none of its effects, so a pass read from its own
/// stack can't come back round to itself.
pub(super) fn model_pass(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    (t, frame_t): (f64, f64),
    frame_pixels: &HashMap<Uuid, &CompLayerPixels>,
    (visited, by): (&[Uuid], For),
    read: lumit_core::fx::effects::scene_pass::SceneRead,
) -> LayerInputDraw {
    let mut bare = layer.clone();
    bare.effects.clear();
    // A matte layer is often hidden, and the row reads it all the same.
    bare.switches.visible = true;
    bare.switches.solo = lumit_core::model::any_picture_solo(comp);
    let (draws, camera) = below_draws_cloned(
        doc,
        comp,
        std::slice::from_ref(&bare),
        t,
        frame_t,
        None,
        frame_pixels,
        &mut visited.to_vec(),
        (by.clone, by.on, 1.0),
        None,
        by.sampled,
    );
    let mut input = picture_of(comp, draws, camera, t);
    if let Some(n) = input.nested.as_mut() {
        n.read = Some(read);
    }
    LayerInputDraw::Layer(input)
}

pub(super) fn reaching<'c>(
    comp: Cow<'c, Composition>,
    layer: Uuid,
    t: f64,
) -> Cow<'c, Composition> {
    let clocks = GroupClocks::new(&comp);
    let at = clocks.comp_time(layer, t);
    let cut_off = |l: &&Layer| l.id == layer && !clocks.in_span(l, t);
    if !comp.layers.iter().any(|l| cut_off(&l)) {
        return comp;
    }
    let grid = |s: f64| Rational::from_f64_on_grid(s, Rational::FLICK_DEN).ok();
    let mut comp = comp.into_owned();
    if let (Some(from), Some(to)) = (grid(at - 1.0), grid(at + 1.0)) {
        for l in comp.layers.iter_mut().filter(|l| l.id == layer) {
            l.in_point.0 = l.in_point.0.min(from);
            l.out_point.0 = l.out_point.0.max(to);
        }
    }
    Cow::Owned(comp)
}

pub(super) fn index_of(id: Uuid, seen: &Layer, stored: &Layer) -> usize {
    let first = |of: &dyn Fn(Uuid) -> bool| seen.effects.iter().position(|e| of(e.id));
    first(&|e| e == id)
        .or_else(|| first(&|e| stored.effects.iter().any(|s| s.id == e)))
        .unwrap_or(seen.effects.len())
}

type Seating<'a> = &'a dyn Fn(&mut DofInputDraw, super::room::Seat);

pub(super) fn own_picture_at(
    doc: &Arc<Document>,
    comp: &Composition,
    (at, frame_t): (Moment, f64),
    frame_pixels: &HashMap<Uuid, &CompLayerPixels>,
    (visited, keys): (&[Uuid], Option<&dyn NestedKeyer>),
    by: For,
    (owner, upto, reach): (Uuid, Uuid, bool),
) -> Option<(DofInputDraw, Option<super::room::Seat>)> {
    let mut probe = Probe::Own {
        owner,
        upto,
        found: None,
    };
    let mut within = GroupClocks::new(comp).on_clock(comp, at.on);
    if reach {
        within = reaching(within, owner, at.time);
    }
    comp_walk(
        doc,
        &within,
        at.time,
        frame_t,
        frame_pixels,
        &mut visited.to_vec(),
        keys,
        true,
        by.walk(&at, frame_t),
        Some(&mut probe),
    );
    match probe {
        Probe::Own { found, .. } => found,
        _ => None,
    }
}

/// Effect `e` on layer `owner`'s pictures at the moments its stack names at
/// comp time `t`, first first, each made by walking the comp again at that
/// moment. Absent unless `e` is the effect in its stack that shows them.
pub(super) fn own_moments_pictures(
    doc: &Arc<Document>,
    comp: &Composition,
    (t, frame_t): (f64, f64),
    frame_pixels: &HashMap<Uuid, &CompLayerPixels>,
    (visited, keys): (&[Uuid], Option<&dyn NestedKeyer>),
    by: For,
    (owner, e, wrapped, seat): (Uuid, &EffectInstance, bool, Seating<'_>),
) -> LayerInputDraw {
    let strip = lumit_core::fx::effects::film_strip::live(e);
    let mut comp = Cow::Borrowed(comp);
    if let Some(at) = comp.layers.iter().position(|l| l.id == owner && strip) {
        let worn = lumit_core::planes::sources::only_wearing(&comp.layers[at], e.id);
        if let Some(worn) = worn {
            comp.to_mut().layers[at] = worn;
        }
    }
    let comp = &*comp;
    let Some(layer) = comp.layers.iter().find(|l| l.id == owner) else {
        return LayerInputDraw::Absent;
    };
    let clocks = GroupClocks::new(comp);
    let lt = clocks.local_time(layer, t);
    let layer = &*lumit_core::grade::groups::seen_at(doc, layer, lt);
    let _on = lumit_core::expression::OnLayer::of(layer, lt);
    let markers = lumit_core::fx::markers::MarkerContext::for_layer(comp, layer);
    let at_index = layer.effects.iter().position(|x| x.id == e.id);
    let at_index = at_index.unwrap_or(layer.effects.len());
    let Some(moments) = lumit_core::fx::moments::effect_own_moments(layer, at_index, lt, &markers)
    else {
        return LayerInputDraw::Absent;
    };
    let trails = wrapped && strip && super::follow::trails(doc, layer, at_index);
    let start = layer.start_offset.0.to_f64();
    let on = clocks.on(owner, by.on.map_or(frame_t, |on| on.frame));
    let picture = |at: f64| -> LayerInputDraw {
        let at = Moment {
            time: at + start,
            on,
        };
        let by = For {
            rebuild: true,
            ..by
        };
        if trails {
            let who = (layer, at_index);
            let times = (at, frame_t);
            let trail = super::follow::trail_at(doc, comp, who, times, frame_pixels, visited, by);
            return trail.map_or(LayerInputDraw::Absent, LayerInputDraw::Layer);
        }
        let from = (visited, keys);
        own_picture_at(
            doc,
            comp,
            (at, frame_t),
            frame_pixels,
            from,
            by,
            (owner, e.id, true),
        )
        .map_or(LayerInputDraw::Absent, |(mut d, at)| {
            if let Some(at) = at {
                seat(&mut d, at);
            }
            LayerInputDraw::Layer(d)
        })
    };
    LayerInputDraw::Several(moments.times().into_iter().map(picture).collect())
}
