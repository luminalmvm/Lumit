use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::fx::crop_reach::{crop_reach, fills_empty};
use lumit_core::fx::effects::blur::Blur;
use lumit_core::fx::effects::glow::Glow;
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::{
    Composition, EffectInstance, EffectNamespace, EffectValue, Layer, LayerKind, LightDef,
    LightKind,
};

use uuid::Uuid;

use super::raster_scale::{stepped, Part, Seen};
use super::SHAPE_RASTER_PIXELS;
use crate::placement::world_placement;

const GRID: f64 = 256.0;
const PADS: [f64; 4] = [512.0, 384.0, 256.0, 128.0];

const FRACTIONS: f64 = 256.0;

pub(super) struct Sight {
    pub(super) shown: f32,
    part: Option<Part>,
    still: Option<(f64, [f64; 2])>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Region {
    pub(crate) part: Part,
    pub(crate) size: (u32, u32),
    pub(crate) scale: f64,
    pub(crate) corner: [u32; 2],
}

impl Sight {
    pub(super) fn seen(&self, reach: &Reach) -> Option<Part> {
        let [x, y] = reach.across;
        let part = self.part?;
        Some([part[0] - x, part[1] - y, part[2] + x, part[3] + y])
    }
}

pub(super) struct Reach {
    across: [f64; 2],
    softened: f64,
    lens: bool,
    fills: bool,
}

const SMOOTH: f64 = 12.0;
const BLUR_TEXELS: f64 = 24.0;

impl Reach {
    pub(super) fn sharpest_scale(&self) -> f64 {
        (BLUR_TEXELS / self.softened).log2().ceil().exp2()
    }
}

fn stays_soft(e: &EffectInstance) -> bool {
    matches!(e.effect.match_name.as_str(), "blur" | "glow")
        && matches!(e.param("blend"), None | Some(EffectValue::Choice(0)))
}

fn softness(ops: &lumit_core::fx::params::ResolvedStack, already: f64) -> Option<f64> {
    ops.iter().try_fold(already, |soft, op| {
        if op.def.schema().match_name == "glow" {
            let glow = Glow::read(op.params);
            let spreads = soft > 0.0 && glow.packed().0.edge.is_none();
            return spreads.then_some(soft.min(f64::from(glow.radius)));
        }
        let (radius, _, mix) = Blur::read(op.params).packed();
        Some(if mix >= 1.0 {
            soft.max(f64::from(radius))
        } else {
            soft
        })
    })
}

#[derive(Default)]
pub(crate) struct Readers(std::cell::OnceCell<Found>);

struct Found {
    layers: Vec<(Uuid, Uuid)>,
    shadows: bool,
    surrounds: bool,
}

impl Readers {
    fn of(&self, comp: &Composition) -> &Found {
        self.0.get_or_init(|| {
            let rows = (comp.layers.iter()).flat_map(lumit_core::model_material::and_effects);
            let live = comp.effects().chain(rows).filter(|e| e.enabled);
            let named = live.flat_map(|e| {
                e.params.iter().filter_map(|p| match p.value {
                    EffectValue::Layer(Some(id)) => Some((e.id, id)),
                    _ => None,
                })
            });
            let light = |wanted: fn(&LightDef) -> bool| {
                let mut layers = comp.layers.iter();
                layers.any(|l| matches!(&l.kind, LayerKind::Light { light } if wanted(light)))
            };
            Found {
                layers: named.collect(),
                shadows: light(|l| l.casts_shadows),
                surrounds: light(|l| l.kind == LightKind::Environment),
            }
        })
    }
}

pub(super) fn reach(
    (comp, layer): (&Composition, &Layer),
    lt: f64,
    context: &Arc<ExpressionContext>,
    (seen, readers): (&Seen, &Readers),
) -> Option<Reach> {
    let found = readers.of(comp);
    let off = |effect: Uuid| !layer.switches.fx && layer.effects.iter().any(|own| own.id == effect);
    let reads_this = |&(effect, id): &(Uuid, Uuid)| id == layer.id && !off(effect);
    let lens = seen.blurs(layer.switches.three_d);
    if layer.switches.three_d && found.shadows
        || layer.puppet.is_some()
        || crate::puppet::previewing(layer.id).is_some()
        || found.layers.iter().any(reads_this)
        || found.surrounds && comp.feeds_environment(layer.id)
        || lumit_core::group::effects_pass_to(comp, layer.id)
    {
        return None;
    }
    let mut fills = !layer.paint.is_empty();
    let live = || {
        layer
            .effects
            .iter()
            .chain(&layer.styles)
            .filter(|e| e.enabled && layer.switches.fx)
    };
    if live().next().is_none() {
        return Some(Reach {
            across: [0.0; 2],
            softened: 0.0,
            lens,
            fills,
        });
    }
    let reads_a_layer = |e: &EffectInstance| {
        e.params
            .iter()
            .any(|p| matches!(p.value, EffectValue::Layer(Some(_))))
    };
    if !layer.graph.is_empty()
        || live().any(|e| e.effect.namespace != EffectNamespace::Builtin || reads_a_layer(e))
    {
        return None;
    }
    let mut softened = live().all(stays_soft).then_some(0.0);
    let mut across = [0.0; 2];
    for stack in [&layer.effects, &layer.styles] {
        let ops = lumit_core::fx::resolved::resolve_stack(
            stack,
            lt,
            f64::from(comp.width).hypot(f64::from(comp.height)) as f32,
            1.0,
            &lumit_core::fx::markers::MarkerContext::for_layer(comp, layer),
            context.clone(),
        );
        let [x, y] = crop_reach(&ops)?;
        across = [across[0] + f64::from(x), across[1] + f64::from(y)];
        fills |= ops.iter().any(|op| fills_empty(&op));
        softened = softened.and_then(|soft| softness(&ops, soft));
    }
    Some(Reach {
        across,
        softened: softened.unwrap_or(0.0),
        lens,
        fills,
    })
}

pub(super) fn seen_part(
    (comp, layer): (&Composition, &Layer),
    t_comp: f64,
    context: &Arc<ExpressionContext>,
    seen: &Seen,
    (size, shift): ((f64, f64), (f32, f32)),
) -> Sight {
    let three_d = layer.switches.three_d;
    let box_of = |world| {
        let to_box = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [-shift.0, -shift.1, 0.0, 1.0],
        ];
        lumit_gpu::composite::concat_place(world, to_box)
    };
    let world = box_of(world_placement(comp, layer, t_comp, context.clone()));
    let still = seen.still(world, three_d, size);
    let (mut shown, mut part) = seen.view(world, three_d, size);
    let dt = comp.frame_seconds();
    for off in shutter(comp, layer) {
        let t = t_comp + off * dt;
        let at = Arc::new(ExpressionContext {
            comp_time: t,
            ..(**context).clone()
        });
        let world = box_of(world_placement(comp, layer, t, at));
        let seen = if seen.spliced() {
            *seen
        } else {
            seen.at_camera(crate::track::camera_pose(&context.document, comp, t))
        };
        let (s, p) = seen.view(world, three_d, size);
        shown = shown.max(s);
        part = match (part, p) {
            (Some(a), Some(b)) => Some([
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]),
            (a, b) => a.or(b),
        };
    }
    Sight { shown, part, still }
}

pub(super) fn scale() -> f64 {
    f64::from(crate::plan::draft_scale().unwrap_or_else(crate::plan::output_scale))
}

pub(super) fn whole_scale(shown: f32, (w, h): (f64, f64)) -> f64 {
    let most = (SHAPE_RASTER_PIXELS / (w * h)).sqrt().max(1.0);
    let card = f64::from(lumit_core::largest_picture::card());
    (f64::from(shown) * scale())
        .clamp(scale(), most)
        .min(card / w.max(h).max(1.0))
}

const STEP: f64 = 64.0;
const EDGE: f64 = 2.0;
const WORTH: u64 = 1 << 16;

pub(super) fn drawn_part(
    whole: Part,
    (w, h): (u32, u32),
    drawn: Option<Part>,
    seen: Option<Part>,
    reach: &Reach,
) -> Option<[u32; 4]> {
    if reach.fills {
        return None;
    }
    let span = |axis: usize, n: u32| {
        let (from, to) = (whole[axis], whole[axis + 2]);
        let k = f64::from(n) / (to - from).max(1e-9);
        let Some(drawn) = drawn else {
            return (0, n.min(STEP as u32));
        };
        let pad = reach.across[axis] * k + EDGE;
        let (mut low, mut high) = ((drawn[axis] - from) * k, (drawn[axis + 2] - from) * k);
        if let Some(seen) = seen {
            low = low.max(((seen[axis] - from) * k / GRID).floor() * GRID);
            high = high.min(((seen[axis + 2] - from) * k / GRID).ceil() * GRID);
        }
        let low = (low - pad).max(0.0);
        let high = (high + pad).max(low);
        let low = ((low / STEP).floor() * STEP).min(f64::from(n) - 1.0) as u32;
        let high = ((high / STEP).ceil() * STEP).min(f64::from(n)) as u32;
        (low, high.max(low + 1))
    };
    let ((x0, x1), (y0, y1)) = (span(0, w), span(1, h));
    let (all, kept) = (
        u64::from(w) * u64::from(h),
        u64::from(x1 - x0) * u64::from(y1 - y0),
    );
    (all.saturating_sub(kept) >= WORTH && kept <= all / 4 * 3).then_some([x0, y0, x1, y1])
}

pub(super) fn frame(sight: &Sight, natural: (f64, f64), reach_of: &Reach) -> Option<Region> {
    let Reach {
        across: reach,
        softened,
        lens,
        ..
    } = *reach_of;
    if lens {
        return None;
    }
    let sharpest = reach_of.sharpest_scale();
    let part = sight.part.map(|[x0, y0, x1, y1]| {
        [
            (x0 - reach[0]).max(0.0),
            (y0 - reach[1]).max(0.0),
            (x1 + reach[0]).min(natural.0),
            (y1 + reach[1]).min(natural.1),
        ]
    });
    let still = sight.still.filter(|_| crate::plan::draft_scale().is_none());
    let landed = still.and_then(|(k, corner)| {
        let k = (k * scale()).min(sharpest);
        let smooth = Some(stepped(k))
            .filter(|&k| softened * k >= SMOOTH && fits(natural.0 * k + 1.0, natural.1 * k + 1.0));
        match smooth {
            Some(k) => on_grid(k, [0.0; 2], part, natural),
            None => on_grid(k, corner.map(|c| c * scale()), part, natural),
        }
    });
    landed.or_else(|| {
        let want = (f64::from(sight.shown) * scale()).min(sharpest);
        let magnified = want > whole_scale(sight.shown, natural) * (1.0 + 1e-6);
        let part = part.filter(|_| magnified)?;
        pick(want, part, natural)
    })
}

fn fits(w: f64, h: f64) -> bool {
    let card = f64::from(lumit_core::largest_picture::card());
    w >= 1.0 && h >= 1.0 && w * h <= SHAPE_RASTER_PIXELS && w.max(h) <= card
}

fn on_grid(k: f64, corner: [f64; 2], part: Option<Part>, natural: (f64, f64)) -> Option<Region> {
    if !(k.is_finite() && k > 0.0 && corner.iter().all(|c| c.is_finite())) {
        return None;
    }
    let [fx, fy] = corner.map(|c| ((c - c.floor()) * FRACTIONS).round() / FRACTIONS);
    let end = |n: f64, f: f64| (n * k + f - 1e-4).ceil().max(1.0);
    let ends = (end(natural.0, fx), end(natural.1, fy));
    let landed = |x0: f64, y0: f64, x1: f64, y1: f64| Region {
        part: [(x0 - fx) / k, (y0 - fy) / k, (x1 - fx) / k, (y1 - fy) / k],
        size: ((x1 - x0) as u32, (y1 - y0) as u32),
        scale: k,
        corner: [x0 as u32, y0 as u32],
    };
    if fits(ends.0, ends.1) {
        return Some(landed(0.0, 0.0, ends.0, ends.1));
    }
    let part = part?;
    let span = |lo: f64, hi: f64, f: f64, pad: f64, end: f64| {
        let a = (((lo * k + f - pad) / GRID).floor() * GRID).max(0.0);
        let b = (((hi * k + f + pad) / GRID).ceil() * GRID).min(end);
        (a, b)
    };
    PADS.iter().find_map(|&pad| {
        let (x0, x1) = span(part[0], part[2], fx, pad, ends.0);
        let (y0, y1) = span(part[1], part[3], fy, pad, ends.1);
        fits(x1 - x0, y1 - y0).then(|| landed(x0, y0, x1, y1))
    })
}

fn shutter(comp: &Composition, layer: &Layer) -> Vec<f64> {
    if !layer.switches.motion_blur || crate::plan::draft_scale().is_some() {
        return Vec::new();
    }
    let offsets = comp.motion_blur.sample_offsets();
    match (offsets.first(), offsets.last()) {
        (Some(&a), Some(&b)) => vec![a, b],
        _ => Vec::new(),
    }
}

fn pick(want: f64, part: Part, natural: (f64, f64)) -> Option<Region> {
    let card = f64::from(lumit_core::largest_picture::card());
    let k = stepped(want);
    if !(k.is_finite() && k > 0.0) {
        return None;
    }
    let ends = ((natural.0 * k).ceil(), (natural.1 * k).ceil());
    let span = |lo: f64, hi: f64, pad: f64, end: f64| {
        let a = (((lo * k - pad) / GRID).floor() * GRID).max(0.0);
        let b = (((hi * k + pad) / GRID).ceil() * GRID).min(end);
        (a, b)
    };
    for pad in PADS {
        let (x0, x1) = span(part[0], part[2], pad, ends.0);
        let (y0, y1) = span(part[1], part[3], pad, ends.1);
        if fits(x1 - x0, y1 - y0) {
            return Some(Region {
                part: [x0 / k, y0 / k, x1 / k, y1 / k],
                size: ((x1 - x0) as u32, (y1 - y0) as u32),
                scale: k,
                corner: [x0 as u32, y0 as u32],
            });
        }
    }
    let (pw, ph) = (part[2] - part[0] + 2.0 / k, part[3] - part[1] + 2.0 / k);
    let k = (SHAPE_RASTER_PIXELS / (pw * ph))
        .sqrt()
        .min((card - 2.0) / pw.max(ph))
        .min(k);
    if !(k.is_finite() && k > 0.0) {
        return None;
    }
    let ends = ((natural.0 * k).ceil(), (natural.1 * k).ceil());
    let x0 = (part[0] * k).floor().max(0.0);
    let y0 = (part[1] * k).floor().max(0.0);
    let x1 = (part[2] * k).ceil().min(ends.0).max(x0 + 1.0);
    let y1 = (part[3] * k).ceil().min(ends.1).max(y0 + 1.0);
    Some(Region {
        part: [x0 / k, y0 / k, x1 / k, y1 / k],
        size: ((x1 - x0) as u32, (y1 - y0) as u32),
        scale: k,
        corner: [x0 as u32, y0 as u32],
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use lumit_core::anim::Property;
    use lumit_core::mask::BezierPath;
    use lumit_core::model::{Document, LayerKind, LinearColour};
    use lumit_core::shape::modifier::ShapeEntry;
    use std::sync::Arc;

    const WHITE: LinearColour = LinearColour([1.0; 4]);

    fn red(
        kind: LayerKind,
        anchor: (f64, f64),
        position: (f64, f64),
        scale: f64,
    ) -> Option<Vec<Vec<u8>>> {
        let mut renderer = crate::headless::HeadlessRenderer::new().ok()?;
        let mut doc = Document::new();
        let mut settings = lumit_core::edits::CompSettings::default();
        (settings.width, settings.height) = (1920, 1080);
        settings.background = [0.0, 0.0, 0.0, 1.0];
        let (comp, ops) = lumit_core::edits::new_comp_ops(&doc, settings, None);
        for op in &ops {
            lumit_core::ops::apply(&mut doc, op).unwrap();
        }
        let duration = doc.comp(comp).unwrap().duration.0;
        let mut layer =
            lumit_core::edits::base_layer("Art".into(), kind, duration, Default::default());
        let tr = &mut layer.transform;
        (tr.anchor_x, tr.anchor_y) = (Property::fixed(anchor.0), Property::fixed(anchor.1));
        (tr.position_x, tr.position_y) = (Property::fixed(position.0), Property::fixed(position.1));
        (tr.scale_x, tr.scale_y) = (Property::fixed(scale), Property::fixed(scale));
        let add = lumit_core::ops::Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(layer),
        };
        lumit_core::ops::apply(&mut doc, &add).unwrap();
        let (rgba, w, _) = renderer.render_rgba(&Arc::new(doc), comp, 0, 1.0).unwrap();
        let rows = rgba.chunks_exact(w as usize * 4);
        Some(
            rows.map(|r| r.iter().step_by(4).copied().collect())
                .collect(),
        )
    }

    fn filled(paths: Vec<BezierPath>) -> LayerKind {
        let item = |p| ShapeEntry::Item(lumit_core::shape::ShapeItem::filled("Art", p, WHITE));
        LayerKind::Shape {
            contents: paths.into_iter().map(item).collect(),
        }
    }

    #[test]
    fn a_blurred_shape_keeps_its_drawing_as_it_slides_and_a_sharp_one_does_not() {
        let framed = |k: f64, x: f64, softened: f64| {
            let sight = super::Sight {
                shown: k as f32,
                part: None,
                still: Some((k, [x, 0.0])),
            };
            let across = [softened; 2];
            let (lens, fills) = (false, false);
            super::frame(
                &sight,
                (400.0, 300.0),
                &super::Reach {
                    across,
                    softened,
                    lens,
                    fills,
                },
            )
        };
        let at = framed(0.95, 10.25, 80.0);
        assert!(at.is_some());
        assert!(at == framed(0.95, 10.75, 80.0) && at == framed(0.97, 11.5, 80.0));
        assert!(framed(0.95, 10.25, 2.0) != framed(0.95, 10.75, 2.0));
        let scale = |k, softened| framed(k, 0.0, softened).map(|r| r.scale);
        assert_eq!(
            (scale(3.4, 120.0), scale(3.4, 96.0)),
            (Some(0.25), Some(0.25))
        );
        assert_eq!(scale(2.0, 12.0), Some(2.0));
    }

    #[test]
    fn art_stays_sharp_once_its_effects_are_off() {
        let mut doc = Document::new();
        let (comp, ops) = lumit_core::edits::new_comp_ops(&doc, Default::default(), None);
        for op in &ops {
            lumit_core::ops::apply(&mut doc, op).unwrap();
        }
        let base = doc.comp(comp).unwrap().clone();
        let framed = |name: &str, edit: &dyn Fn(&mut lumit_core::model::Layer)| {
            let mut comp = base.clone();
            let mut layer = crate::build::render_below_at_tests::text_layer(0.0);
            let mut e = lumit_core::fx::builtins::instantiate(name).unwrap();
            for p in &mut e.params {
                if let lumit_core::model::EffectValue::Layer(named) = &mut p.value {
                    *named = Some(layer.id);
                }
            }
            layer.effects.push(e);
            edit(&mut layer);
            comp.layers.push(layer);
            let doc = Arc::new(doc.clone());
            let context = lumit_core::model::comp_context(&doc, &comp, 0.0);
            let seen = super::Seen::own(crate::track::camera_pose(&doc, &comp, 0.0), &comp);
            super::reach(
                (&comp, &comp.layers[0]),
                0.0,
                &context,
                (&seen, &Default::default()),
            )
            .is_some()
        };
        for name in ["twirl", "lens_flare"] {
            assert!(!framed(name, &|_| {}), "{name} on");
            assert!(framed(name, &|l| l.switches.fx = false), "{name}, fx off");
            assert!(framed(name, &|l| l.effects[0].enabled = false), "{name}");
        }
    }

    #[test]
    fn only_the_layer_an_effect_reads_is_drawn_whole() {
        let mut doc = Document::new();
        let (comp, ops) = lumit_core::edits::new_comp_ops(&doc, Default::default(), None);
        for op in &ops {
            lumit_core::ops::apply(&mut doc, op).unwrap();
        }
        let mut comp = doc.comp(comp).unwrap().clone();
        for _ in 0..4 {
            comp.layers
                .push(crate::build::render_below_at_tests::text_layer(0.0));
        }
        let read = comp.layers[2].id;
        let mut e = lumit_core::fx::builtins::instantiate("set_matte").unwrap();
        for p in &mut e.params {
            if let lumit_core::model::EffectValue::Layer(named) = &mut p.value {
                *named = Some(read);
            }
        }
        comp.layers[1].switches.fx = false;
        comp.layers[1].effects.push(e);
        let doc = Arc::new(doc);
        let context = lumit_core::model::comp_context(&doc, &comp, 0.0);
        let seen = super::Seen::own(crate::track::camera_pose(&doc, &comp, 0.0), &comp);
        let readers = super::Readers::default();
        let framed =
            |layer| super::reach((&comp, layer), 0.0, &context, (&seen, &readers)).is_some();
        let framed: Vec<bool> = comp.layers.iter().map(framed).collect();
        assert_eq!(framed, [true, true, false, true]);
    }

    #[test]
    fn art_the_camera_blurs_is_drawn_whole_inside_a_collapsed_precomp_too() {
        let mut doc = Document::new();
        let (comp, ops) = lumit_core::edits::new_comp_ops(&doc, Default::default(), None);
        for op in &ops {
            lumit_core::ops::apply(&mut doc, op).unwrap();
        }
        let mut comp = doc.comp(comp).unwrap().clone();
        comp.layers
            .push(crate::build::render_below_at_tests::text_layer(0.0));
        let context = lumit_core::model::comp_context(&Arc::new(doc), &comp, 0.0);
        let mut camera = lumit_core::camera::default_pose(1920.0, 1080.0);
        let place = lumit_gpu::composite::place_matrix(
            (0.0, 0.0),
            (0.0, 0.0),
            (100.0, 100.0),
            0.0,
            0.0,
            0.0,
            0.0,
        );
        let lens = |camera, three_d| {
            let seen = super::Seen::own(camera, &comp).within(place, three_d);
            super::reach(
                (&comp, &comp.layers[0]),
                0.0,
                &context,
                (&seen, &Default::default()),
            )
            .unwrap()
            .lens
        };
        assert!(!lens(camera, true));
        camera.dof = Some(lumit_core::model::CameraDof {
            focus_distance: 100.0,
            aperture: 50.0,
            blur_level: 100.0,
        });
        assert!(lens(camera, true));
        assert!(!lens(camera, false));
    }

    #[test]
    fn a_circle_shown_at_96x_keeps_a_sharp_edge() {
        let circle = lumit_core::mask::Mask::ellipse(500.0, 500.0, 500.0, 500.0).path;
        let Some(red) = red(filled(vec![circle]), (500.0, 0.0), (960.0, 540.0), 9600.0) else {
            return;
        };
        let down = |y: usize| red[y][960];
        assert!(
            down(500) < 10 && down(580) > 245,
            "dark above the edge, lit below"
        );
        let ramp = (500..580)
            .filter(|&y| (10..=245).contains(&down(y)))
            .count();
        assert!(ramp <= 3, "the edge spans {ramp} pixels");
    }

    #[test]
    fn a_letter_shown_at_96x_keeps_its_edges_sharp() {
        let mut layer = crate::build::render_below_at_tests::text_layer(0.0);
        let LayerKind::Text { document } = &mut layer.kind else {
            return;
        };
        (document.text, document.size) = ("H".into(), 100.0);
        document.fill = WHITE;
        let Some(red) = red(layer.kind, (4.0, 30.0), (960.0, 540.0), 9600.0) else {
            return;
        };
        let across = &red[540];
        let lit = across.iter().filter(|&&v| v > 245).count();
        let ramp = across.iter().filter(|v| (10..=245).contains(*v)).count();
        assert!((200..1900).contains(&lit), "a stem crosses, {lit} lit");
        assert!(ramp <= 4, "its edges span {ramp} pixels");
    }

    #[test]
    fn an_edge_on_a_whole_pixel_is_clean_on_a_layer_half_a_pixel_off() {
        let block = |x: f64, w: f64| lumit_core::mask::Mask::rectangle(x, 0.0, w, 40.0).path;
        let art = filled(vec![block(0.0, 10.0), block(20.5, 20.0)]);
        let Some(red) = red(art, (0.0, 0.0), (100.5, 100.0), 100.0) else {
            return;
        };
        assert_eq!(red[120][119..123], [0, 0, 255, 255]);
        assert_eq!(red[120][139..143], [255, 255, 0, 0]);
    }

    #[test]
    fn a_hidden_box_round_the_art_changes_nothing() {
        let block = lumit_core::mask::Mask::rectangle(700.0, 500.0, 300.0, 200.0).path;
        let around = lumit_core::mask::Mask::rectangle(0.0, 0.0, 1600.0, 1200.0).path;
        let item = |p| lumit_core::shape::ShapeItem::filled("Art", p, WHITE);
        let mut holder = item(around);
        holder.fill_hidden = true;
        let contents = [holder, item(block.clone())].map(ShapeEntry::Item).to_vec();
        let whole = [0.0, 0.0, 1600.0, 1200.0];
        let reach = super::Reach {
            across: [100.0; 2],
            softened: 0.0,
            lens: false,
            fills: false,
        };
        let part = |drawn| super::drawn_part(whole, (1600, 1200), drawn, None, &reach);
        let seen = |seen| super::drawn_part(whole, (1600, 1200), Some(whole), Some(seen), &reach);
        assert_eq!(
            seen([600.0, 300.0, 900.0, 500.0]),
            Some([384, 128, 1152, 640])
        );
        assert_eq!(seen(whole), None);
        assert_eq!(
            part(Some([700.0, 500.0, 1000.0, 700.0])),
            Some([576, 384, 1152, 832])
        );
        assert_eq!(part(None), Some([0, 0, 64, 64]));
        assert_eq!(part(Some(whole)), None);
        let painted = super::Reach {
            fills: true,
            ..reach
        };
        assert_eq!(
            super::drawn_part(whole, (1600, 1200), None, None, &painted),
            None
        );
        let place = |kind, anchor| red(kind, anchor, (960.0, 540.0), 73.0);
        let held = place(LayerKind::Shape { contents }, (800.0, 600.0));
        let bare = place(filled(vec![block]), (100.0, 100.0));
        let (Some(held), Some(bare)) = (held, bare) else {
            return;
        };
        let off = |(a, b): (&u8, &u8)| a.abs_diff(*b);
        let pixels = held.iter().flatten().zip(bare.iter().flatten());
        assert!(pixels.map(off).max() <= Some(1));
        assert!(held[540][960] > 245);
    }

    #[test]
    fn a_glow_after_a_blur_is_as_soft_as_the_blur() {
        let soft = |stack: &[(&str, f64)]| {
            let effects: Vec<_> = (stack.iter())
                .map(|(name, radius)| {
                    let mut e = lumit_core::fx::builtins::instantiate(name).unwrap();
                    let row = e.params.iter_mut().find(|p| p.id == "radius").unwrap();
                    row.value = lumit_core::model::EffectValue::Float(Property::fixed(*radius));
                    e
                })
                .collect();
            let ops = lumit_core::fx::resolved::resolve_stack(
                &effects,
                0.0,
                1000.0,
                1.0,
                &lumit_core::fx::markers::MarkerContext::NONE,
                Arc::new(lumit_core::expression::ExpressionContext::detached()),
            );
            super::softness(&ops, 0.0)
        };
        assert_eq!(soft(&[("blur", 14.0), ("glow", 90.0)]), Some(14.0));
        assert_eq!(soft(&[("blur", 14.0), ("glow", 6.0)]), Some(6.0));
        assert_eq!(soft(&[("glow", 90.0)]), None);
        assert_eq!(soft(&[("glow", 90.0), ("blur", 14.0)]), None);
    }
}
