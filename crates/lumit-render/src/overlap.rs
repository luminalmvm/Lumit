//! Two clips overlapping on a picture row, mixed where they are drawn: a
//! dissolve no stack on the row reads other frames in, the dissolve of one that
//! plays a composition or a solid, and every Transition effect.
//!
//! Each clip's own stack runs on its own picture, so the two footage pictures
//! can't be mixed where they are decoded, as a dissolve with a time effect still
//! is. The outgoing one comes along beside the incoming one instead, filed under
//! a moment nothing else asks for (`lumit_core::sequence::transition`).

use std::collections::HashMap;
use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::fx::temporal::FlowWant;
use lumit_core::group::retime::GroupClocks;
use lumit_core::model::CameraPose;
use lumit_core::model::{Composition, Document, EffectInstance, Layer, LayerKind};
use lumit_core::sequence::effect_stack::is_intrinsic;
use lumit_core::sequence::transition::{self, Side, Sweep};
use lumit_core::sequence::{Clip, ClipSource, Shown};
use lumit_gpu::composite::Blend;
use lumit_media::decode::PixelFormat;
use uuid::Uuid;

use crate::build::{clip_placement, read_draw};
use crate::decode::{CompJob, CompLayerPixels, Cut};
use crate::draw::{CompLayerDraw, DrawSource};

/// The moment an outgoing clip's picture is filed under on the incoming clip's
/// layer. No temporal effect asks for it, as none is ever this far away.
const ACROSS: f64 = f64::INFINITY;

/// What the incoming clip's job carries of the outgoing clip inside an overlap.
/// `whole` is a job for another moment, which a temporal effect above reads, and
/// that stays a dissolve.
pub(crate) fn under_incoming(
    (doc, layer): (&Document, &Layer),
    shown: Shown<'_>,
    whole: bool,
    under: Option<CompJob>,
) -> Cut {
    let Shown::Two {
        outgoing,
        incoming,
        gain,
        ..
    } = shown
    else {
        return Cut::Under(1.0, under);
    };
    if whole || !transition::drawn_apart(doc, layer, outgoing, incoming) {
        Cut::Under(gain, under)
    } else {
        Cut::Moment(ACROSS, under)
    }
}

pub(crate) fn plays(clip: &Clip) -> bool {
    matches!(clip.source, ClipSource::Comp(_) | ClipSource::Solid(_))
}

pub(crate) fn natural(
    doc: &Document,
    clip: &Clip,
    lp: Option<&CompLayerPixels>,
) -> Option<(u32, u32)> {
    match clip.source {
        ClipSource::Footage(_) => lp.map(|p| (p.natural_w, p.natural_h)),
        ClipSource::Comp(_) => {
            lumit_core::multicam::nested_for(doc, clip).map(|n| (n.width, n.height))
        }
        ClipSource::Solid(def) => doc.solid(def).map(|s| (s.width, s.height)),
        ClipSource::Adjustment => None,
    }
}

pub(crate) fn drawn(doc: &Document, layer: &Layer, shown: Shown<'_>) -> bool {
    match shown {
        Shown::Nothing => false,
        Shown::One { clip, .. } => plays(clip),
        Shown::Two {
            outgoing, incoming, ..
        } => {
            plays(outgoing)
                || plays(incoming)
                || transition::drawn_apart(doc, layer, outgoing, incoming)
        }
    }
}

pub(crate) fn decoded(shown: Shown<'_>) -> Shown<'_> {
    match shown {
        Shown::Nothing => Shown::Nothing,
        Shown::One { clip, .. } | Shown::Two { incoming: clip, .. } => {
            Shown::One { clip, gain: 1.0 }
        }
    }
}

pub(crate) fn neighbours(
    doc: &Document,
    layer: &Layer,
    clocks: &GroupClocks<'_>,
    t: f64,
    dt: f64,
) -> Vec<(i32, Vec<(i32, FlowWant)>)> {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return Vec::new();
    };
    let lt = |o: i32| clocks.local_step(layer, t, o, dt);
    let ids = |lt: f64| match lumit_core::sequence::shown_at(clips, lt) {
        Shown::Nothing => [None, None],
        Shown::One { clip, .. } => [Some(clip.id), None],
        Shown::Two {
            outgoing, incoming, ..
        } => [Some(outgoing.id), Some(incoming.id)],
    };
    let crosses = |o| {
        let (now, then) = (lt(0), lt(o));
        ids(now) != ids(then)
            || lumit_core::sequence::active_clip(clips, now)
                .is_some_and(|clip| cut_inside(doc, clip, now, then))
    };
    crate::plan::moments::rebuild_offsets(layer, lt(0), dt, crosses)
}

fn cut_inside(doc: &Document, clip: &Clip, a: f64, b: f64) -> bool {
    lumit_core::multicam::nested_for(doc, clip).is_some_and(|nested| {
        let at = |lt| clip.nested_time(&nested, lt);
        lumit_core::fx::temporal::cut_between(&nested.layers, at(a), at(b))
    })
}

pub(crate) fn own_neighbours(
    doc: &Document,
    layer: &Layer,
    clip: &Clip,
    clocks: &GroupClocks<'_>,
    t: f64,
    dt: f64,
) -> Vec<(i32, Vec<(i32, FlowWant)>)> {
    let effects = transition::stack_of(doc, layer, clip);
    if effects.is_empty() {
        return Vec::new();
    }
    let lt = |o: i32| clocks.local_step(layer, t, o, dt);
    let crosses = |o| !clip.contains(lt(o)) || cut_inside(doc, clip, lt(0), lt(o));
    let mut offsets = crate::plan::moments::stack_offsets(&effects, true, lt(0), dt, crosses);
    offsets.retain(|(o, _)| clip.contains(lt(*o)));
    offsets
}

pub(crate) fn under(job: &CompJob) -> Option<&CompJob> {
    job.cuts.iter().find_map(|cut| match cut {
        Cut::Under(_, under) => under.as_ref(),
        Cut::Moment(at, under) if *at == ACROSS => under.as_ref(),
        _ => None,
    })
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub(crate) fn separate_picture(job: &CompJob) -> Option<(f64, &CompJob)> {
    match job.cuts.as_slice() {
        [Cut::Moment(at, Some(under))] if *at == ACROSS => Some((*at, under)),
        _ => None,
    }
}

pub(crate) fn dissolve(
    rgba: &mut Arc<Vec<u8>>,
    (width, height, format): (u32, u32, PixelFormat),
    below: Option<&CompLayerPixels>,
    gain: f64,
) {
    use lumit_core::pixels;
    use lumit_media::decode::depth;
    let under_format = below.map_or(format, |p| p.format);
    let below = below
        .and_then(|p| Some((p, p.source.host()?)))
        .map(|(p, rgba)| {
            let (w, h, fast) = (p.width, p.height, pixels::Resample::Fast);
            if (w, h) == (width, height) {
                Arc::clone(rgba)
            } else if p.format == PixelFormat::Srgb8 {
                Arc::new(pixels::letterbox_resize(rgba, w, h, width, height, fast))
            } else if p.format == PixelFormat::Srgb16 {
                let codes: Vec<_> = rgba
                    .chunks_exact(2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
                    .collect();
                let fitted = pixels::letterbox_resize(&codes, w, h, width, height, fast);
                Arc::new(fitted.iter().flat_map(|v| v.to_le_bytes()).collect())
            } else {
                let floats: Vec<f32> = (0..rgba.len() / 16)
                    .flat_map(|n| pixels::f32_px(rgba, n))
                    .collect();
                let fitted = pixels::letterbox_resize(&floats, w, h, width, height, fast);
                Arc::new(fitted.iter().flat_map(|v| v.to_le_bytes()).collect())
            }
        });
    let below = below.as_ref().map(|p| p.as_slice());
    let rgba = Arc::make_mut(rgba);
    if let Some(under) = below {
        if format != under_format || format == PixelFormat::Srgb16 {
            return depth::dissolve(rgba, format, under, under_format, gain);
        }
    }
    match format {
        PixelFormat::Srgb8 => pixels::dissolve_rgba(rgba, below, gain),
        PixelFormat::LinearF32 => pixels::dissolve_f32(rgba, below, gain),
        PixelFormat::Srgb16 => depth::fade(rgba, gain),
    }
}

pub(crate) fn source(layer: &Layer, lp: &CompLayerPixels, lt: f64) -> Option<Arc<Vec<u8>>> {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return None;
    };
    let under = across(lp)?;
    let Shown::Two { gain, .. } = lumit_core::sequence::shown_at(clips, lt) else {
        return None;
    };
    let mut rgba = Arc::clone(lp.source.host()?);
    dissolve(
        &mut rgba,
        (lp.width, lp.height, lp.format),
        Some(under),
        gain,
    );
    Some(rgba)
}

fn across(lp: &CompLayerPixels) -> Option<&CompLayerPixels> {
    let moment = lp.shutter.iter().find(|(at, _)| *at == ACROSS);
    moment.and_then(|(_, picture)| picture.as_deref())
}

pub(crate) fn alone<'a>(
    doc: &Document,
    comp: &Composition,
    lt: impl Fn(&Layer) -> f64,
    pixels: &HashMap<Uuid, &'a CompLayerPixels>,
) -> Option<HashMap<Uuid, &'a CompLayerPixels>> {
    let row = doc.comp(comp.id)?;
    let mut out = None;
    for layer in &comp.layers {
        let LayerKind::Sequence { clips } = &layer.kind else {
            continue;
        };
        let stored = row.layers.iter().find(|l| l.id == layer.id);
        let Some(LayerKind::Sequence { clips: all }) = stored.map(|l| &l.kind) else {
            continue;
        };
        let (Shown::One { clip, .. }, Shown::Two { outgoing, .. }) = (
            lumit_core::sequence::shown_at(clips, lt(layer)),
            lumit_core::sequence::shown_at(all, lt(layer)),
        ) else {
            continue;
        };
        let under = pixels.get(&layer.id).copied().and_then(across);
        if let Some(under) = under.filter(|_| clip.id == outgoing.id) {
            let out = out.get_or_insert_with(|| pixels.clone());
            out.insert(layer.id, under);
        }
    }
    out
}

pub(crate) fn pixels_of(
    lp: &CompLayerPixels,
    clip: Uuid,
    outgoing: Option<Uuid>,
) -> &CompLayerPixels {
    let moment = Some(clip)
        .filter(|id| Some(*id) == outgoing)
        .and_then(|_| across(lp));
    moment.unwrap_or(lp)
}

pub(crate) type Picture = (DrawSource, (f32, f32));

pub(crate) fn part(layer: &Layer, (source, size): Picture, natural: (f32, f32)) -> CompLayerDraw {
    let mut draw = read_draw(layer, source, size);
    draw.position = (natural.0 * 0.5, natural.1 * 0.5);
    let fit = (natural.0 / size.0.max(1.0)).min(natural.1 / size.1.max(1.0));
    draw.scale = (fit * 100.0, fit * 100.0);
    // Its stack is resolved at the picture's own size, and drawn at the
    // preview's, so px rows follow the picture down.
    draw.fx_ref_width = Some(size.0);
    draw
}

/// The two drawn as one picture the size of the incoming clip's, which is the
/// layer's across the overlap as it is where two footage clips are mixed. A mix
/// has no name of its own, and each composition inside it keeps the one it was
/// given.
pub(crate) fn mix(draws: Vec<CompLayerDraw>, natural: (f32, f32), lt: f64) -> Picture {
    (
        DrawSource::Nested {
            width: natural.0 as u32,
            height: natural.1 as u32,
            background: [0.0, 0.0, 0.0, 0.0],
            draws,
            camera: None,
            key: None,
            paint: Vec::new(),
            paint_time: lt,
            flow: None,
            scale: 1.0,
            held: false,
        },
        natural,
    )
}

/// A footage or solid picture drawn once into one of its own size, so its
/// colour has its alpha in it before a stack runs on it, as a comp clip's has.
pub(crate) fn whole(layer: &Layer, picture: Picture, lt: f64) -> Picture {
    match picture.0 {
        DrawSource::Pixels { .. } => {
            let size = picture.1;
            mix(vec![part(layer, picture, size)], size, lt)
        }
        _ => picture,
    }
}

pub(crate) fn mixed(
    (doc, comp, layer): (&Document, &Composition, &Layer),
    going: (Picture, f64),
    coming: (Picture, f64),
    apart: Option<(Option<&EffectInstance>, (&Clip, &Clip), f64)>,
    (lt, frame_lt, context): (f64, f64, Arc<ExpressionContext>),
    run: impl FnMut(&Layer, &Clip, &mut CompLayerDraw),
) -> Picture {
    match apart {
        Some((Some(effect), clips, gain)) => wiped(
            (doc, comp, layer),
            going.0,
            coming.0,
            effect,
            clips,
            gain,
            (lt, frame_lt),
            context,
            run,
        ),
        _ => {
            let own = apart.map(|(_, clips, _)| clips);
            dissolved(
                (doc, comp, layer),
                (lt, frame_lt, context),
                going,
                coming,
                own,
                run,
            )
        }
    }
}

pub(crate) fn seen(
    (doc, comp, layer): (&Document, &Composition, &Layer),
    clips: &lumit_core::sequence::list::Clips,
    (lt, frame_lt, context): (f64, f64, Arc<ExpressionContext>),
    natural: (f32, f32),
    mut then: impl FnMut(&Clip) -> Option<Picture>,
) -> Option<(Vec<CompLayerDraw>, Option<CameraPose>)> {
    let picture = match lumit_core::sequence::shown_at(clips, lt) {
        Shown::Nothing => None,
        Shown::One { clip, gain } if plays(clip) => then(clip).map(|p| faded(layer, p, gain, lt)),
        Shown::One { clip, .. } => then(clip),
        Shown::Two {
            outgoing, incoming, ..
        } if !plays(outgoing) && !plays(incoming) => then(incoming),
        Shown::Two {
            outgoing,
            incoming,
            gain,
            ..
        } => match (then(outgoing), then(incoming)) {
            (Some(going), Some(coming)) => Some(mixed(
                (doc, comp, layer),
                (going, 1.0 - gain),
                (coming, gain),
                None,
                (lt, frame_lt, context),
                |_, _, _| {},
            )),
            (Some(p), None) => Some(faded(layer, p, 1.0 - gain, lt)),
            (None, Some(p)) => Some(faded(layer, p, gain, lt)),
            (None, None) => None,
        },
    }?;
    Some(match picture {
        (DrawSource::Nested { draws, camera, .. }, size) if size == natural => (draws, camera),
        other => (vec![part(layer, other, natural)], None),
    })
}

pub(crate) fn faded(layer: &Layer, picture: Picture, share: f64, lt: f64) -> Picture {
    if share >= 1.0 {
        return picture;
    }
    let size = picture.1;
    let mut draw = part(layer, picture, size);
    draw.opacity = (share * 100.0) as f32;
    mix(vec![draw], size, lt)
}

/// A dissolve: both, each at its share, the second laid on the first with
/// [`Blend::Plus`], as `lumit_core::pixels::dissolve_rgba` mixes two footage
/// clips, so two whole pictures sum to a whole one. Drawn apart, each clip's
/// own stack runs on its own picture first, as it does where it shows alone.
fn canvas(
    comp: &Composition,
    (outgoing, incoming): (&Clip, &Clip),
    size: (f32, f32),
) -> (f32, f32) {
    let placed = |c: &&Clip| c.placement.is_some() || c.effects.iter().any(is_intrinsic);
    if [outgoing, incoming].iter().any(placed) {
        (comp.width as f32, comp.height as f32)
    } else {
        size
    }
}

fn clip_coverage(draw: &mut CompLayerDraw, clip: &Clip, lt: f64) {
    if !clip.masks.is_empty() {
        let (w, h) = draw.natural_size;
        draw.mask_cov = Some(crate::build::kept_raster::coverage(
            &clip.masks,
            (w as u32, h as u32),
            lt - clip.place_start.to_f64(),
        ));
    }
}

fn place_part(
    clip: &Clip,
    draw: &mut CompLayerDraw,
    own: &mut Layer,
    comp: &Composition,
    times: (f64, f64),
    context: &Arc<ExpressionContext>,
) {
    if let Some(placement) =
        clip_placement::take(clip, own, comp, times, context, |_| Default::default())
    {
        draw.position = draw.anchor;
        draw.scale = (100.0, 100.0);
        placement.apply(draw);
    }
}

fn dissolved(
    (doc, comp, layer): (&Document, &Composition, &Layer),
    (lt, frame_lt, context): (f64, f64, Arc<ExpressionContext>),
    (going, away): (Picture, f64),
    (coming, here): (Picture, f64),
    apart: Option<(&Clip, &Clip)>,
    mut run: impl FnMut(&Layer, &Clip, &mut CompLayerDraw),
) -> Picture {
    let natural = apart.map_or(coming.1, |pair| canvas(comp, pair, coming.1));
    let mut under = part(layer, going, natural);
    under.opacity = (away * 100.0) as f32;
    let mut over = part(layer, coming, natural);
    over.opacity = (here * 100.0) as f32;
    over.blend = Blend::Plus;
    if let Some((outgoing, incoming)) = apart {
        for (draw, clip) in [(&mut under, outgoing), (&mut over, incoming)] {
            clip_coverage(draw, clip, lt);
            let stack = transition::stack_of(doc, layer, clip);
            if stack.is_empty() {
                continue;
            }
            let mut own = layer.clone();
            (own.effects, own.styles, own.switches.fx) = (stack.into_owned(), Vec::new(), true);
            place_part(clip, draw, &mut own, comp, (lt, frame_lt), &context);
            run(&own, clip, draw);
        }
    }
    mix(vec![under, over], natural, lt)
}

/// A transition: the outgoing clip with the effect run on it after its own
/// stack, swept to `u`, over the incoming clip whole. A kind that sweeps both
/// clips runs it on the incoming clip too, and a Peak kind dissolves the two.
/// Spatial rows are px@comp, and each stack runs on its clip's own picture, as
/// a layer's does. The effect's keys are stored from the incoming clip's start.
#[allow(clippy::too_many_arguments)]
fn wiped(
    (doc, comp, layer): (&Document, &Composition, &Layer),
    going: Picture,
    coming: Picture,
    effect: &EffectInstance,
    (outgoing, incoming): (&Clip, &Clip),
    u: f64,
    (lt, frame_lt): (f64, f64),
    context: Arc<ExpressionContext>,
    mut prepare: impl FnMut(&Layer, &Clip, &mut CompLayerDraw),
) -> Picture {
    let (going, coming) = (whole(layer, going, lt), whole(layer, coming, lt));
    let natural = canvas(comp, (outgoing, incoming), coming.1);
    let size = going.1;
    let local = lt - incoming.place_start.to_f64();
    let swept = |side, (w, h): (f32, f32)| {
        let mut swept = [transition::swept(
            effect,
            u,
            side,
            f64::from(w),
            f64::from(h),
            local,
        )];
        lumit_core::preset::shift_keys(&mut swept, incoming.place_start);
        swept
    };
    let mut gone = transition::stack_of(doc, layer, outgoing).into_owned();
    let pair = transition::edge::plugin(&effect.effect.match_name).is_some();
    if !pair {
        gone.extend(swept(Side::Out, size));
    }
    let mut come = transition::stack_of(doc, layer, incoming).into_owned();
    let sweep = transition::kind(&effect.effect.match_name).map(|k| k.sweep);
    if matches!(sweep, Some(Sweep::Both | Sweep::Peak { .. })) {
        come.extend(swept(Side::In, coming.1));
    }
    let mut run = |draw: &mut CompLayerDraw, stack: Vec<EffectInstance>, clip: &Clip| {
        let mut own = layer.clone();
        clip_coverage(draw, clip, lt);
        (own.effects, own.styles, own.switches.fx) = (stack, Vec::new(), true);
        place_part(clip, draw, &mut own, comp, (lt, frame_lt), &context);
        prepare(&own, clip, draw);
    };
    let mut coming = part(layer, coming, natural);
    run(&mut coming, come, incoming);
    let mut going = part(layer, going, natural);
    run(&mut going, gone, outgoing);
    if pair {
        return (
            DrawSource::Transition(Box::new(crate::draw::TransitionDraw {
                effect: effect.clone(),
                local,
                frame: lt / frame_lt.max(1e-9),
                progress: u,
                size: (natural.0 as u32, natural.1 as u32),
                from: going,
                to: coming,
            })),
            natural,
        );
    }
    let draws = match transition::share(effect, u) {
        Some(here) => {
            going.opacity *= (1.0 - here) as f32;
            coming.opacity *= here as f32;
            coming.blend = Blend::Plus;
            vec![going, coming]
        }
        None if transition::incoming_over(effect) => vec![going, coming],
        None if size == natural && transition::side_by_side(effect, local) => {
            coming.blend = Blend::Plus;
            vec![going, coming]
        }
        None => vec![coming, going],
    };
    mix(draws, natural, lt)
}
