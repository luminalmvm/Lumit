use super::placed_in_3d;
use super::shadows::shadow_only;
use crate::draw::CompLayerDraw;
use crate::model_layer::{middle, model_run_order};

/// The order a segment's layers draw in: each run of adjacent 3D layers
/// farthest first, as After Effects draws them, with how each draw is cut
/// where layers pass through each other (a layer cut into pieces draws once
/// per piece). A 2D layer ends a run, even one drawn on a collapsed 3D
/// precomp's plane, and so does an adjustment layer, which already splits
/// the segments. With no 3D layer, or no camera (only a Sequence mix, whose
/// parts are 2D), the stack order stands.
pub(super) fn draw_order(
    layers: &[CompLayerDraw],
    textures: &[wgpu::Texture],
    grown: &[(f32, f32)],
    camera: Option<(glam::Mat4, [f32; 3])>,
    emitters: &[(usize, glam::Vec3)],
) -> Vec<(usize, Option<lumit_gpu::composite::Cut>)> {
    // A layer there only for its shadows draws nothing, so it neither takes
    // a place nor cuts anything.
    let shown = |i: &usize| !shadow_only(&layers[*i]);
    let Some((view_proj, eye)) = camera.filter(|_| layers.iter().any(|l| l.three_d)) else {
        return (0..layers.len()).filter(shown).map(|i| (i, None)).collect();
    };
    let mut order = Vec::with_capacity(layers.len());
    let mut start = 0;
    while start < layers.len() {
        let end = (start..layers.len())
            .find(|&i| !layers[i].three_d || layers[i].ends_run)
            .unwrap_or(layers.len());
        let run: Vec<usize> = (start..end).filter(shown).collect();
        let worlds: Vec<glam::Mat4> = run
            .iter()
            .map(|&i| placed_in_3d(&textures[i], &layers[i], grown[i]).world())
            .collect();
        // A motion-blurred layer draws as a flat smear, which can't be cut
        // itself, so whatever it crosses is cut along its plane instead.
        let flat: Vec<bool> = run.iter().map(|&i| !layers[i].mb.is_empty()).collect();
        // A run holding a model or particles in the scene is cut by depth
        // throughout, the model placed by the middle of its box and the
        // particles by their emitter.
        let middles: Vec<_> = run
            .iter()
            .map(|&i| {
                let emitter = emitters.iter().find(|(k, _)| *k == i).map(|(_, at)| *at);
                middle(&layers[i]).or(emitter)
            })
            .collect();
        let sorted = if middles.iter().any(Option::is_some) {
            model_run_order(&worlds, &middles, &flat, view_proj)
        } else {
            lumit_gpu::composite::order::depth_order(&worlds, &flat, view_proj, eye)
        };
        order.extend(
            sorted
                .into_iter()
                .filter_map(|(i, cut)| Some((*run.get(i)?, cut))),
        );
        if end < layers.len() && shown(&end) {
            order.push((end, None));
        }
        start = end + 1;
    }
    order
}

pub(super) fn runs_of<'a>(
    layers: &[CompLayerDraw],
    order: &[usize],
    placed: &[lumit_gpu::composite::CompositeLayer<'a>],
) -> Vec<Vec<lumit_gpu::composite::CompositeLayer<'a>>> {
    let mut runs = Vec::new();
    let mut run = Vec::new();
    for (&i, at) in order.iter().zip(placed) {
        let Some(l) = layers.get(i) else {
            run.push(at.clone());
            continue;
        };
        let copies = copies(l, at);
        if !l.three_d || l.ends_run {
            runs.push(std::mem::take(&mut run));
            runs.push(copies);
        } else {
            run.extend(copies);
        }
    }
    runs.push(run);
    runs
}

const DEPTH_COPIES: usize = 16;

fn copies<'a>(
    l: &CompLayerDraw,
    at: &lumit_gpu::composite::CompositeLayer<'a>,
) -> Vec<lumit_gpu::composite::CompositeLayer<'a>> {
    let n = l.mb.len();
    if n == 0 || !l.three_d {
        return vec![at.clone()];
    }
    let picks = n.min(DEPTH_COPIES);
    let (dx, dy) = (at.anchor.0 - l.anchor.0, at.anchor.1 - l.anchor.1);
    (0..picks)
        .map(|k| {
            let s = &l.mb[if picks == 1 {
                0
            } else {
                k * (n - 1) / (picks - 1)
            }];
            lumit_gpu::composite::CompositeLayer {
                position: s.position,
                anchor: (s.anchor.0 + dx, s.anchor.1 + dy),
                scale: s.scale,
                rotation_deg: s.rotation_deg,
                z: s.z,
                rotation_x_deg: s.rotation_x_deg,
                rotation_y_deg: s.rotation_y_deg,
                pre: s.pre.or(l.pre),
                ..at.clone()
            }
        })
        .collect()
}

pub(super) fn gas_under(
    placed: &[lumit_gpu::composite::CompositeLayer<'_>],
    layers: &[CompLayerDraw],
    order: &[usize],
) -> usize {
    let smear = |k: usize| {
        order
            .get(k)
            .and_then(|&i| layers.get(i))
            .is_some_and(|l| l.three_d && !l.mb.is_empty())
    };
    placed
        .iter()
        .enumerate()
        .position(|(k, l)| l.three_d || smear(k))
        .unwrap_or(placed.len())
}
