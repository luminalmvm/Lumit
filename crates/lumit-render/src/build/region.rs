use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::model::{Composition, EffectValue, Layer};

use super::raster_scale::{stepped, Part, Seen};
use super::SHAPE_RASTER_PIXELS;
use crate::placement::world_placement;

const GRID: f64 = 256.0;
const PADS: [f64; 4] = [512.0, 384.0, 256.0, 128.0];

pub(crate) struct Region {
    pub(crate) part: Part,
    pub(crate) size: (u32, u32),
}

pub(super) fn whole_only(comp: &Composition, layer: &Layer) -> bool {
    let read_by = |l: &Layer| {
        l.effects.iter().any(|e| {
            e.params
                .iter()
                .any(|p| matches!(p.value, EffectValue::Layer(Some(id)) if id == layer.id))
        })
    };
    layer.effects.iter().any(|e| e.enabled)
        || layer.styles.iter().any(|s| s.enabled)
        || layer.puppet.is_some()
        || crate::puppet::previewing(layer.id).is_some()
        || comp.layers.iter().any(read_by)
}

pub(super) fn seen_part(
    (comp, layer): (&Composition, &Layer),
    t_comp: f64,
    context: &Arc<ExpressionContext>,
    seen: &Seen,
    (size, shift): ((f64, f64), (f32, f32)),
) -> (f32, Option<Part>) {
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
    let (mut shown, mut part) = seen.view(world, three_d, size);
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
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
    (shown, part)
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

pub(super) fn pick(want: f64, part: Part, natural: (f64, f64)) -> Option<Region> {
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
    let fits =
        |w: f64, h: f64| w >= 1.0 && h >= 1.0 && w * h <= SHAPE_RASTER_PIXELS && w.max(h) <= card;
    for pad in PADS {
        let (x0, x1) = span(part[0], part[2], pad, ends.0);
        let (y0, y1) = span(part[1], part[3], pad, ends.1);
        if fits(x1 - x0, y1 - y0) {
            return Some(Region {
                part: [x0 / k, y0 / k, x1 / k, y1 / k],
                size: ((x1 - x0) as u32, (y1 - y0) as u32),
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
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use lumit_core::anim::Property;
    use lumit_core::model::{Document, LayerKind, LinearColour};
    use lumit_core::shape::modifier::ShapeEntry;
    use std::sync::Arc;

    #[test]
    fn a_circle_shown_at_96x_keeps_a_sharp_edge() {
        let Ok(mut renderer) = crate::headless::HeadlessRenderer::new() else {
            return;
        };
        let mut doc = Document::new();
        let mut settings = lumit_core::edits::CompSettings::default();
        (settings.width, settings.height) = (1920, 1080);
        settings.background = [0.0, 0.0, 0.0, 1.0];
        let (comp, ops) = lumit_core::edits::new_comp_ops(&doc, settings, None);
        for op in &ops {
            lumit_core::ops::apply(&mut doc, op).unwrap();
        }
        let circle = lumit_core::mask::Mask::ellipse(500.0, 500.0, 500.0, 500.0).path;
        let white = LinearColour([1.0; 4]);
        let contents = vec![ShapeEntry::Item(lumit_core::shape::ShapeItem::filled(
            "Circle", circle, white,
        ))];
        let duration = doc.comp(comp).unwrap().duration.0;
        let kind = LayerKind::Shape { contents };
        let mut layer =
            lumit_core::edits::base_layer("Circle".into(), kind, duration, Default::default());
        let tr = &mut layer.transform;
        (tr.anchor_x, tr.anchor_y) = (Property::fixed(500.0), Property::zero());
        (tr.position_x, tr.position_y) = (Property::fixed(960.0), Property::fixed(540.0));
        (tr.scale_x, tr.scale_y) = (Property::fixed(9600.0), Property::fixed(9600.0));
        let add = lumit_core::ops::Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(layer),
        };
        lumit_core::ops::apply(&mut doc, &add).unwrap();
        let (rgba, w, _) = renderer.render_rgba(&Arc::new(doc), comp, 0, 1.0).unwrap();
        let red = |y: u32| rgba[((y * w + 960) * 4) as usize];
        assert!(
            red(500) < 10 && red(580) > 245,
            "dark above the edge, lit below"
        );
        let ramp = (500..580).filter(|&y| (10..=245).contains(&red(y))).count();
        assert!(ramp <= 3, "the edge spans {ramp} pixels");
    }
}
