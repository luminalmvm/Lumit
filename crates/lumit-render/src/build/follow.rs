//! **Time effects that follow their layer's motion** (`lumit_core::fx::follow`).
//! Echo, Motion blur, Timewarp and Posterize time read their layer at other
//! moments. Read from the layer's own picture, those moments held nothing its
//! Position, Scale or Rotation keys move, nor what the effects above were
//! doing then, so a moving Text layer had to be precomposed first.
//!
//! Here the layer is drawn into a comp-sized picture as the effects above the
//! time effect leave it, placed by its own transform and its parents', the
//! way a group header wraps its members. That picture is built again at each
//! moment the effect reads: as neighbour frames for Echo and Motion blur, as
//! the pictures Timewarp shows, or held whole for Posterize time. The effect
//! and every effect after it, with the layer's styles, run on it in comp
//! space. The layer's blend mode and Matte apply to the finished picture.

use std::collections::HashMap;
use std::sync::Arc;

use lumit_core::fx::follow::{self, Follow};
use lumit_core::group::retime::{GroupClocks, Moment};
use lumit_core::model::{
    BlendMode, Composition, Document, EffectNamespace, Layer, LayerKind, MotionBlur,
};
use uuid::Uuid;

use super::samples::pixels_at_moment;
use super::{
    analysed_frame, blend_of, comp_walk, moments, moments::picture_of, strip_temporal_inputs, Walk,
};
use crate::decode::CompLayerPixels;
use crate::draw::{CompLayerDraw, DrawSource, Extras, LayerInputDraw};
use crate::placement::BakedPlace;

pub(super) use follow::split;

pub(super) fn split_in(doc: &Document, layer: &Layer, rebuild: bool) -> Option<(usize, Follow)> {
    split(doc, layer).filter(|(_, how)| !rebuild || *how == Follow::Hold)
}

type Pixels<'a> = HashMap<Uuid, &'a CompLayerPixels>;

fn held_pixels<'a>(
    (planned, now): (&Pixels<'a>, &Pixels<'a>),
    layer: Uuid,
    (held, frame_t, dt): (&Moment, f64, f64),
) -> Pixels<'a> {
    let (tag, frame) = held.on.map_or((0.0, frame_t), |on| (on.tag, on.frame));
    let offset = tag + crate::plan::moments::moment_offset(held.time, frame, dt);
    let filed = |lp: &&CompLayerPixels| {
        let mut moments = lp.shutter.iter();
        offset == 0.0 || moments.any(|(o, _)| o.to_bits() == offset.to_bits())
    };
    let mut pixels = planned.clone();
    if !planned.get(&layer).is_some_and(filed) {
        match now.get(&layer) {
            Some(lp) => pixels.insert(layer, lp),
            None => pixels.remove(&layer),
        };
    }
    pixels
}

pub(super) struct Frame<'a> {
    pub doc: &'a Arc<Document>,
    pub comp: &'a Composition,
    pub layer: &'a Layer,
    pub split: (usize, Follow),
    /// The comp time and the frame's own.
    pub t: (f64, f64),
    /// The layer time, the time its effects resolve at, and the frame's own.
    pub lt: (f64, f64, f64),
}

impl Extras {
    pub(super) fn onto(
        self,
        d: &mut CompLayerDraw,
        (fx_ids, fx): (Vec<Uuid>, lumit_core::fx::params::ResolvedStack),
    ) {
        (d.fx_ids, d.fx) = (fx_ids, fx);
        d.colour_tables = self.colour_tables;
        d.dof_inputs = self.dof_inputs;
        d.mattes = self.mattes;
        d.mask_paths = self.mask_paths;
        d.roto_mattes = self.roto_mattes;
        d.planes = self.planes;
        d.points_schedules = self.points_schedules;
        d.flare_lens_files = self.flare_lens_files;
        d.graph_fx = self.graph_fx;
    }
}

#[derive(Default)]
pub(super) struct Spliced {
    pub held: Option<f64>,
    from: Option<f64>,
    echoes: Vec<(i32, f64)>,
    unseen: Vec<i32>,
}

impl Spliced {
    pub(super) fn of(
        doc: &Document,
        comp: &Composition,
        clocks: &GroupClocks<'_>,
        layer: &Layer,
        (t, frame): (f64, f64),
        spliced: bool,
    ) -> Self {
        let Some((at, how)) =
            split(doc, layer).filter(|_| spliced && clocks.on(layer.id, t).is_none())
        else {
            return Self::default();
        };
        match how {
            Follow::Hold => {
                let held = follow::times(doc, comp, clocks, layer, t, frame)
                    .first()
                    .copied();
                Self {
                    held: held.map(|held| clocks.local_time_at(layer, &held)),
                    from: held.map(|held| held.time),
                    ..Self::default()
                }
            }
            Follow::Neighbours if window_is_the_echoes(layer, at) => {
                let dt = 1.0 / comp.frame_rate.fps().max(1.0);
                let lt = clocks.local_time(layer, t);
                let tail = follow::tail(layer, at, how);
                let reads = follow::neighbour_moments(clocks, &tail, (t, frame), lt, dt);
                let gone = reads
                    .iter()
                    .filter(|(_, at, measure)| measure.is_none() && !clocks.in_span_at(layer, at));
                Self {
                    unseen: gone.map(|(o, ..)| *o).collect(),
                    echoes: reads.into_iter().map(|(o, m, _)| (o, m.time)).collect(),
                    ..Self::default()
                }
            }
            _ => Self::default(),
        }
    }

    pub(super) fn sees(&self, offset: i32) -> bool {
        !self.unseen.contains(&offset)
    }

    pub(super) fn at(&self, offset: i32, t: f64, dt: f64) -> f64 {
        let echo = self.echoes.iter().find(|(o, _)| *o == offset);
        let from = self.from.unwrap_or(t);
        echo.map_or(from + f64::from(offset) * dt, |(_, at)| *at)
    }

    pub(super) fn local(
        &self,
        clocks: &GroupClocks<'_>,
        layer: &Layer,
        offset: i32,
        (t, dt): (f64, f64),
    ) -> f64 {
        let own = self.at(offset, clocks.comp_time(layer.id, t), dt);
        lumit_core::time::layer_time(own, layer.start_offset.0)
    }
}

type Decoded = (i32, Arc<Vec<u8>>, u32, u32);

impl Spliced {
    pub(super) fn decoded(&self, now: &CompLayerPixels, t: f64, fps: f64) -> Vec<Decoded> {
        let then = |(o, at): &(i32, f64)| {
            let off = crate::plan::moments::moment_offset(*at, t, 1.0 / fps.max(1.0));
            let mut moments = now.shutter.iter();
            let (_, p) = moments.find(|(m, _)| m.to_bits() == off.to_bits())?;
            let p = p.as_deref()?;
            Some((*o, Arc::clone(p.source.host()?), p.width, p.height))
        };
        if self.echoes.is_empty() {
            let frames = now.temporal.iter();
            return frames
                .map(|(o, rgba)| (*o, Arc::clone(rgba), now.width, now.height))
                .collect();
        }
        let seen = self.echoes.iter().filter(|(o, _)| self.sees(*o));
        seen.filter_map(then).collect()
    }
}

fn window_is_the_echoes(layer: &Layer, at: usize) -> bool {
    let mut others = layer.effects.clone();
    others.remove(at);
    !lumit_core::fx::temporal::stack_is_temporal(&others, true)
}

/// A copy of `comp` in which only `layer` draws, as [`follow::inner`] leaves
/// it, with none of its own blend mode or Matte. The other layers stay,
/// hidden, so a parent, an expression or a camera still finds them; cameras
/// and lights stay switched on, since they light and see the layer.
fn inner(comp: &Composition, layer: &Layer, (at, how): (usize, Follow)) -> Composition {
    let mut inner = comp.clone();
    // A group header's effects run on the finished picture, outside. Its
    // Retime still says when the layer is.
    for group in &mut inner.groups {
        group.effects.clear();
        group.pass_through = true;
    }
    for l in &mut inner.layers {
        l.switches.solo = false;
        if l.id == layer.id {
            *l = follow::inner(layer, at, how);
            if how == Follow::Hold && matches!(l.kind, LayerKind::Precomp { .. }) {
                l.effects
                    .retain(|e| e.effect.match_name != "accumulation_mb");
            }
            l.matte = None;
            l.blend = BlendMode::Normal;
            l.switches.solo = false;
            l.switches.visible = true;
        } else if !matches!(l.kind, LayerKind::Camera { .. } | LayerKind::Light { .. }) {
            l.switches.visible = false;
        }
    }
    inner
}

pub(super) fn trails(doc: &Document, layer: &Layer, upto: usize) -> bool {
    let above = follow::inner(layer, upto, Follow::Neighbours);
    split(doc, &above).is_some()
}

pub(super) fn trail_at(
    doc: &Arc<Document>,
    comp: &Composition,
    (layer, upto): (&Layer, usize),
    (tau, frame_t): (Moment, f64),
    pixels: &Pixels<'_>,
    visited: &[Uuid],
    by: moments::For,
) -> Option<crate::draw::DofInputDraw> {
    let alone = inner(comp, layer, (upto, Follow::Neighbours));
    let clocks = GroupClocks::new(comp);
    let within = moments::reaching(clocks.on_clock(&alone, tau.on), layer.id, tau.time);
    let draws = comp_walk(
        doc,
        &within,
        tau.time,
        frame_t,
        pixels,
        &mut visited.to_vec(),
        None,
        false,
        Walk {
            rebuild: false,
            ..by.walk(&tau, frame_t)
        },
        None,
    );
    let (seen, at) = clocks.seen_then(comp, &tau, frame_t);
    let camera = Some(crate::track::camera_pose(doc, &seen, at));
    (!draws.is_empty()).then(|| crate::draw::DofInputDraw {
        moment: true,
        ..picture_of(&seen, draws, camera, at)
    })
}

fn placed_in(
    draws: &[CompLayerDraw],
    layer: Uuid,
    comp: &Composition,
    camera: Option<lumit_core::model::CameraPose>,
) -> Option<BakedPlace> {
    match draws {
        [d] if d.layer == layer => Some(BakedPlace::of(d, (comp.width, comp.height), camera)),
        _ => None,
    }
}

fn path_rows(tail: &Layer) -> impl Iterator<Item = &'static str> + '_ {
    tail.effects
        .iter()
        .filter(|e| e.enabled && e.effect.namespace == EffectNamespace::Builtin)
        .filter_map(|e| lumit_core::fx::catalogue::BUILTIN_DEFS.get(&e.effect.match_name))
        .filter(|def| def.is_image_op())
        .flat_map(|def| def.schema().mask_paths().map(|(row, _)| row))
}

/// The layer's draw as a comp-sized picture of the layer as the effects above
/// its time effect leave it, with that picture at each moment the effect
/// reads, and the rest of the stack to run on them. `None` when the layer
/// draws nothing, so the ordinary path has its say.
#[allow(clippy::too_many_arguments)]
pub(super) fn wrap(
    f: Frame<'_>,
    (planned, pixels_by_layer): (&Pixels<'_>, &Pixels<'_>),
    visited: &mut Vec<Uuid>,
    with: &Walk<'_>,
    resolve: impl Fn(&Layer, f64) -> (Vec<Uuid>, lumit_core::fx::params::ResolvedStack),
    extras: impl Fn(&Layer, f64, (i64, Option<(i64, f32)>), Option<BakedPlace>) -> Extras,
) -> Option<CompLayerDraw> {
    let Frame {
        doc,
        comp,
        layer,
        split: (at, how),
        t: (t, frame_t),
        lt: (lt, effect_lt, _),
    } = f;
    let inner = inner(comp, layer, (at, how));
    let clocks = GroupClocks::new(comp);
    let times = follow::times(
        doc,
        comp,
        &clocks,
        layer,
        t,
        with.on.map_or(frame_t, |on| on.frame),
    );
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let own = match with.strips > 0 {
        true => planned,
        false => pixels_by_layer,
    };
    let held = times.first().filter(|_| how == Follow::Hold).map(|held| {
        let on = held.on.or(with.on);
        let at = (&Moment { on, ..*held }, frame_t, dt);
        held_pixels((planned, pixels_by_layer), layer.id, at)
    });
    let mut walk =
        |tau: Moment, (rebuild, reach): (bool, bool), sampled: bool, mb: Option<MotionBlur>| {
            let forced = mb.map(|mb| lumit_core::fx::temporal::motion_blur_forced(&inner, mb));
            let mut within = clocks.on_clock(forced.as_ref().unwrap_or(&inner), tau.on);
            if reach {
                within = moments::reaching(within, layer.id, tau.time);
            }
            comp_walk(
                doc,
                &within,
                tau.time,
                frame_t,
                held.as_ref().unwrap_or(own),
                visited,
                None,
                false,
                Walk {
                    rebuild,
                    sampled: with.sampled || sampled,
                    video: None,
                    through: None,
                    on: tau.on.or(with.on),
                    ..*with
                },
                None,
            )
        };
    let now = match how {
        Follow::Hold => times.first().copied().unwrap_or(Moment::plain(t)),
        Follow::Neighbours | Follow::Moments => Moment::plain(t),
    };
    let reach = how != Follow::Neighbours;
    let members = walk(now, (with.rebuild, reach), false, None);
    if members.is_empty() {
        return None;
    }
    let tail = follow::tail(layer, at, how);
    // The same picture at another moment. A neighbour carries no neighbours
    // of its own.
    let mut then = |tau: Moment, reach: bool, sampled: bool, mb: Option<MotionBlur>| {
        let mut draws = walk(tau, (true, reach), sampled, mb);
        strip_temporal_inputs(&mut draws);
        draws
    };
    let flow_below: Vec<_> = if how == Follow::Neighbours {
        let frame = with.on.map_or(frame_t, |on| on.frame);
        follow::neighbour_moments(&clocks, &tail, (t, frame), lt, dt)
            .into_iter()
            .map(|(offset, tau, measure)| {
                let (seen, at) = clocks.seen_then(comp, &tau, frame_t);
                (
                    offset,
                    then(tau, false, false, None),
                    Some(crate::track::camera_pose(doc, &seen, at)),
                    measure.into_iter().collect(),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    // Timewarp's pictures: the layer, placed, at each moment it shows. They
    // stand in for the layer's own at those moments, which hold none of its
    // motion. Timewarp is the first effect of the tail, so its slot is first.
    // On a frame where it shows the frame itself it reads no moments, and its
    // slot stays as it was.
    let moments = if how == Follow::Moments {
        times
    } else {
        Vec::new()
    };
    let mut placed = placed_in(
        &members,
        layer.id,
        comp,
        Some(crate::track::camera_pose(doc, comp, t)),
    );
    let mut analysed = (lt, pixels_by_layer.get(&layer.id).copied());
    let markers = lumit_core::fx::markers::MarkerContext::for_layer(comp, layer);
    let nearer = (moments.len() > 1)
        .then(|| {
            let _on = lumit_core::expression::OnLayer::of(layer, lt);
            lumit_core::fx::moments::stack_own_moments(layer.id, &tail.effects, true, lt, &markers)
        })
        .flatten()
        .and_then(|(_, own)| own.b)
        .map_or(0, |(_, weight)| usize::from(weight >= 0.5));
    let moment = moments.get(nearer).copied();
    let at_moment = moment.and_then(|tau| {
        let on = tau.on.or(with.on);
        let times = (tau.time, on.map_or(frame_t, |on| on.frame));
        pixels_at_moment(doc, comp, times, pixels_by_layer, on)
    });
    if let Some(tau) = moment {
        let clocked = clocks.on_clock(comp, tau.on);
        analysed.0 = GroupClocks::new(&clocked).local_time(layer, tau.time);
        if let Some(pixels) = &at_moment {
            analysed.1 = pixels.get(&layer.id).copied();
        }
    }
    let shown: Option<LayerInputDraw> = (!moments.is_empty()).then(|| {
        LayerInputDraw::Several(
            moments
                .into_iter()
                .enumerate()
                .map(|(i, tau)| {
                    let (seen, at) = clocks.seen_then(comp, &tau, frame_t);
                    let camera = Some(crate::track::camera_pose(doc, &seen, at));
                    let draws = then(tau, true, false, None);
                    if i == nearer {
                        placed = placed_in(&draws, layer.id, &seen, camera);
                    }
                    LayerInputDraw::Layer(crate::draw::DofInputDraw {
                        moment: true,
                        ..picture_of(&seen, draws, camera, at)
                    })
                })
                .collect(),
        )
    });
    let (fx_ids, fx) = resolve(&tail, effect_lt);
    let frame = analysed_frame(doc, layer, analysed.0, analysed.1);
    let mut ex = extras(
        &tail,
        effect_lt,
        (frame, analysed.1.and_then(|px| px.blend)),
        placed,
    );
    if let Some(place) = &placed {
        for (row, path) in path_rows(&tail).zip(&mut ex.mask_paths) {
            if row != lumit_core::fx::effects::audio_spectrum::LEVELS_ROW {
                place.carry(path);
            }
        }
    }
    for m in ex.roto_mattes.iter_mut().flatten() {
        m.place = placed;
    }
    for p in ex.planes.iter_mut().flatten() {
        p.place = placed;
    }
    if let (Some(shown), Some(slot)) = (shown, ex.dof_inputs.first_mut()) {
        *slot = shown;
    }
    let on = clocks.on(layer.id, with.on.map_or(frame_t, |on| on.frame));
    for plan in &mut ex.graph_fx {
        super::graph_host::fill(plan, true, |_, at| {
            let tau = Moment {
                time: at.t + layer.start_offset.0.to_f64(),
                on,
            };
            let draws = then(tau, !at.bounded, at.sample, at.forced);
            let (seen, at) = clocks.seen_then(comp, &tau, frame_t);
            let camera = Some(crate::track::camera_pose(doc, &seen, at));
            Some(LayerInputDraw::Layer(picture_of(&seen, draws, camera, at)))
        });
    }
    let (w, h) = (comp.width as f32, comp.height as f32);
    Some(CompLayerDraw {
        layer: layer.id,
        source: DrawSource::Nested {
            width: comp.width,
            height: comp.height,
            background: [0.0, 0.0, 0.0, 0.0],
            draws: members,
            camera: Some(crate::track::camera_pose(doc, comp, t)),
            key: None,
            paint: Vec::new(),
            paint_time: t,
            flow: None,
            scale: 1.0,
            held: how == Follow::Hold,
        },
        natural_size: (w, h),
        position: (w * 0.5, h * 0.5),
        anchor: (w * 0.5, h * 0.5),
        scale: (100.0, 100.0),
        rotation_deg: 0.0,
        // The layer's opacity is in the picture, ghosts and all.
        opacity: 100.0,
        z: 0.0,
        rotation_x_deg: 0.0,
        rotation_y_deg: 0.0,
        three_d: false,
        ends_run: false,
        matte: None,
        display_blend: false,
        blend: blend_of(layer.blend),
        mask_cov: None,
        pre: None,
        fx,
        fx_ids,
        neighbours: Vec::new(),
        flow_fields: Vec::new(),
        colour_tables: ex.colour_tables,
        dof_inputs: ex.dof_inputs,
        mattes: ex.mattes,
        mask_paths: ex.mask_paths,
        roto_mattes: ex.roto_mattes,
        planes: ex.planes,
        points_schedules: ex.points_schedules,
        flare_lens_files: ex.flare_lens_files,
        graph_fx: ex.graph_fx,
        // Resolved at comp scale; the realiser rescales to what it renders at.
        fx_ref_width: Some(w),
        fx_input_key: None,
        mb: Vec::new(),
        lights: Vec::new(),
        material: Default::default(),
        temporal_below: None,
        accumulation_below: None,
        flow_below,
        before: None,
        in_scene: None,
    })
}
