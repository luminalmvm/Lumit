use std::sync::Arc;

use lumit_core::expression::{ExpressionContext, OnLayer};
use lumit_core::model::parent_placement::{own_clock, placements_on_clocks};

/// The world placement matrix of `layer`'s parent chain within `comp` at comp
/// time `t_comp` (layer parenting): `P_top × … × P_grandparent ×
/// P_parent`, each ancestor's `place_matrix` sampled at its own local time
/// (`t_comp − start_offset`). `None` when the layer has no parent. Used as a
/// draw's `pre`, which the GPU applies as `pre × own_placement` — so the child
/// ends up placed inside its parent's coordinate space (After Effects
/// parenting). Cycle- and missing-parent-safe via `model::layer_parent_chain`.
/// Shared by the preview (here) and the export path so the two stay identical.
/// v1 composes the full `place_matrix` (2D plus the 2.5D axes it already
/// carries); no behaviour changes for an unparented layer (`None`).
pub fn parent_world_placement(
    comp: &lumit_core::model::Composition,
    layer: &lumit_core::model::Layer,
    t_comp: f64,
    context: Arc<ExpressionContext>,
) -> Option<[[f32; 4]; 4]> {
    let mut world: Option<[[f32; 4]; 4]> = None;
    let solves = crate::track::solves_for(&context.document);
    for (_, p) in placements_on_clocks(comp, layer, t_comp, &context, solves) {
        let p = place_of(&p);
        world = Some(match world {
            Some(w) => lumit_gpu::composite::concat_place(w, p),
            None => p,
        });
    }
    world
}

pub(crate) fn world_placement(
    comp: &lumit_core::model::Composition,
    layer: &lumit_core::model::Layer,
    t_comp: f64,
    context: Arc<ExpressionContext>,
) -> [[f32; 4]; 4] {
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    let (at, on_clock) = own_clock(&clocks, layer, t_comp, &context);
    let own = own_placement(layer, at, &on_clock);
    match parent_world_placement(comp, layer, t_comp, context) {
        Some(pre) => lumit_gpu::composite::concat_place(pre, own),
        None => own,
    }
}

pub(crate) fn own_placement(
    layer: &lumit_core::model::Layer,
    t_comp: f64,
    context: &Arc<ExpressionContext>,
) -> [[f32; 4]; 4] {
    let shape = matches!(layer.kind, lumit_core::model::LayerKind::Shape { .. });
    let _on = shape.then(|| OnLayer::reading((**context).clone(), layer, t_comp));
    let read = lumit_core::model::context_reader(context, t_comp);
    let mut p = lumit_core::model::placement(layer, t_comp, &read);
    face_camera(layer, context, &mut p);
    place_of(&p)
}

fn face_camera(
    layer: &lumit_core::model::Layer,
    context: &Arc<ExpressionContext>,
    p: &mut lumit_core::model::Placement,
) {
    if layer.transform.orient != lumit_core::orient::Orient::TowardsCamera {
        return;
    }
    let Some((comp, t)) = context.scene() else {
        return;
    };
    let comp = &*lumit_core::group::retime::stilled(&comp, t);
    let read = lumit_core::model::context_reader(context, t);
    let solves = crate::track::solves_for(&context.document);
    lumit_core::orient::face_camera(comp, layer, t, &read, solves, p);
}

#[derive(Clone, Copy)]
pub struct BakedPlace {
    at: lumit_gpu::composite::MbSample,
    natural: (f32, f32),
    three_d: bool,
    comp: (u32, u32),
    camera: Option<lumit_core::model::CameraPose>,
}

impl BakedPlace {
    pub(crate) fn of(
        d: &crate::draw::CompLayerDraw,
        comp: (u32, u32),
        camera: Option<lumit_core::model::CameraPose>,
    ) -> Self {
        Self {
            at: lumit_gpu::composite::MbSample {
                position: d.position,
                anchor: d.anchor,
                scale: d.scale,
                rotation_deg: d.rotation_deg,
                z: d.z,
                rotation_x_deg: d.rotation_x_deg,
                rotation_y_deg: d.rotation_y_deg,
                pre: d.pre,
            },
            natural: d.natural_size,
            three_d: d.three_d,
            comp,
            camera,
        }
    }

    fn onto_comp(&self) -> [[f32; 4]; 4] {
        let own = lumit_gpu::composite::place_matrix(
            self.at.position,
            self.at.anchor,
            self.at.scale,
            self.at.rotation_deg,
            self.at.z,
            self.at.rotation_x_deg,
            self.at.rotation_y_deg,
        );
        self.at
            .pre
            .map_or(own, |pre| lumit_gpu::composite::concat_place(pre, own))
    }

    fn laid(&self, corner: (f32, f32), scale: (f32, f32)) -> [[f32; 4]; 4] {
        let on_layer =
            lumit_gpu::composite::place_matrix(corner, (0.0, 0.0), scale, 0.0, 0.0, 0.0, 0.0);
        lumit_gpu::composite::concat_place(self.onto_comp(), on_layer)
    }

    pub(crate) fn stretched(&self, size: [f32; 2]) -> [[f32; 4]; 4] {
        let (w, h) = (size[0].max(1.0), size[1].max(1.0));
        let scale = (self.natural.0 / w * 100.0, self.natural.1 / h * 100.0);
        self.laid((0.0, 0.0), scale)
    }

    pub(crate) fn centred(&self, size: [f32; 2]) -> [[f32; 4]; 4] {
        let corner = (
            (self.natural.0 - size[0]) * 0.5,
            (self.natural.1 - size[1]) * 0.5,
        );
        self.laid(corner, (100.0, 100.0))
    }

    pub(crate) fn carry(&self, path: &mut lumit_core::mask::MaskPolyline) {
        let place = glam::Mat4::from_cols_array_2d(&self.onto_comp());
        let seen = self
            .camera
            .filter(|_| self.three_d)
            .map(|pose| crate::export::camera_mat(self.comp.0, self.comp.1, pose));
        let to_comp = |p: [f32; 2]| {
            let at = place * glam::vec4(p[0], p[1], 0.0, 1.0);
            let clip = seen.map_or(at, |camera| camera * at);
            (clip.w > 1e-6).then(|| [clip.x / clip.w, clip.y / clip.w])
        };
        let Some(points) = path
            .points
            .iter()
            .map(|&p| to_comp(p))
            .collect::<Option<Vec<_>>>()
        else {
            *path = Default::default();
            return;
        };
        let mut arc = Vec::with_capacity(points.len());
        let mut total = 0.0f32;
        for (i, p) in points.iter().enumerate() {
            if let Some(before) = i.checked_sub(1) {
                if !path.starts_path(i) {
                    total += (p[0] - points[before][0]).hypot(p[1] - points[before][1]);
                }
            }
            arc.push(total);
        }
        let was = path.length();
        let scale = if was > 0.0 { total / was } else { 1.0 };
        path.feather *= scale;
        path.expansion *= scale;
        (path.points, path.arc) = (points, arc);
    }

    pub(crate) fn lay(
        &self,
        compositor: &lumit_gpu::composite::Compositor,
        ctx: &lumit_gpu::GpuContext,
        baked: &wgpu::Texture,
    ) -> wgpu::Texture {
        let size = (baked.width().max(1) as f32, baked.height().max(1) as f32);
        let natural = (self.natural.0.max(1e-3), self.natural.1.max(1e-3));
        let (across, down) = (natural.0 / size.0, natural.1 / size.1);
        let (w, h) = self.comp;
        compositor.composite_with_camera(
            ctx,
            w,
            h,
            [0.0, 0.0, 0.0, 0.0],
            &[lumit_gpu::composite::CompositeLayer {
                texture: baked,
                size,
                position: self.at.position,
                anchor: (self.at.anchor.0 / across, self.at.anchor.1 / down),
                scale: (self.at.scale.0 * across, self.at.scale.1 * down),
                rotation_deg: self.at.rotation_deg,
                opacity: 100.0,
                matte: None,
                blend: lumit_gpu::composite::Blend::Normal,
                z: self.at.z,
                rotation_x_deg: self.at.rotation_x_deg,
                rotation_y_deg: self.at.rotation_y_deg,
                three_d: self.three_d,
                layer_mask: None,
                pre: self.at.pre,
                premultiplied: true,
            }],
            self.camera
                .map(|pose| crate::export::camera_mat(w, h, pose)),
        )
    }
}

pub(crate) fn drawn_placement(
    layer: &lumit_core::model::Layer,
    lt: f64,
    context: &Arc<ExpressionContext>,
) -> lumit_core::model::Placement {
    let read = |p: &lumit_core::anim::Property| p.value_at_with_context(lt, context.clone());
    let flat = !layer.switches.three_d;
    let mut p = lumit_core::orient::placed_at(layer, lt, flat, &read);
    face_camera(layer, context, &mut p);
    p
}

/// What the compositor draws `layer`'s own picture with at layer time `lt`,
/// each property read under `context`: any Orientation turned into the
/// rotations and Anchor Z into the position. A 2D layer's hidden 3D values
/// count as nought, as the compositor draws them.
pub(crate) fn drawn(
    layer: &lumit_core::model::Layer,
    lt: f64,
    context: &Arc<ExpressionContext>,
) -> lumit_gpu::composite::MbSample {
    let p = drawn_placement(layer, lt, context);
    let at = p.flat_position();
    // A Shape layer's art moving under keys moves its picture too.
    let (dx, dy) = lumit_core::model::art_shift(layer, lt);
    // So does a caption moved off where the layer puts it.
    let (cx, cy) = lumit_core::captions::show::moved(layer, context);
    lumit_gpu::composite::MbSample {
        position: (at.0 as f32, at.1 as f32),
        anchor: ((p.anchor.0 - dx - cx) as f32, (p.anchor.1 - dy - cy) as f32),
        scale: (p.scale.0 as f32, p.scale.1 as f32),
        rotation_deg: p.rotation_deg.2 as f32,
        z: at.2 as f32,
        rotation_x_deg: p.rotation_deg.0 as f32,
        rotation_y_deg: p.rotation_deg.1 as f32,
        pre: None,
    }
}

fn place_of(p: &lumit_core::model::Placement) -> [[f32; 4]; 4] {
    let f = |v: (f64, f64, f64)| (v.0 as f32, v.1 as f32, v.2 as f32);
    if let Some(h) = &p.warp {
        let column = |c: usize| [h[0][c] as f32, h[1][c] as f32, 0.0, h[2][c] as f32];
        return [column(0), column(1), [0.0, 0.0, 1.0, 0.0], column(2)];
    }
    lumit_gpu::composite::place_matrix_3d(f(p.position), f(p.anchor), f(p.scale), f(p.rotation_deg))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::edits::{base_layer, new_comp_ops, CompSettings};
    use lumit_core::model::{Document, Layer, LayerKind};
    use lumit_core::ops::{apply, Op};
    use lumit_core::orient::Orient;
    use lumit_core::time::Rational;

    fn ramp(to: f64) -> Property {
        let key = |sec: i64, value: f64| Keyframe {
            time: Rational::new(sec, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let mut p = Property::fixed(0.0);
        p.animation = Animation::Keyframed(vec![key(0, 0.0), key(2, to)]);
        p
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-4, "{a} is not {b}");
    }

    fn placed(edit: impl Fn(&mut Layer), t: f64) -> lumit_core::model::Placement {
        let mut doc = Document::new();
        let (id, ops) = new_comp_ops(&doc, CompSettings::default(), None);
        for op in &ops {
            apply(&mut doc, op).unwrap();
        }
        let duration = doc.comp(id).unwrap().duration.0;
        let mut layer = base_layer("car".into(), LayerKind::Null, duration, Default::default());
        edit(&mut layer);
        let (layer_id, index) = (layer.id, 0);
        let add = Op::AddLayer {
            comp: id,
            index,
            layer: Box::new(layer),
        };
        apply(&mut doc, &add).unwrap();
        let doc = Arc::new(doc);
        let comp = doc.comp(id).unwrap();
        let layer = comp.layers.iter().find(|l| l.id == layer_id).unwrap();
        let context = Arc::new(ExpressionContext {
            document: doc.clone(),
            comp: Some(id),
            layer: Some(layer_id),
            comp_time: t,
            current_depth: 0,
            inputs: None,
        });
        let drawn = drawn_placement(layer, t, &context);
        let own = lumit_core::orient::placed_in(
            comp,
            layer,
            t,
            &lumit_core::model::context_reader(&context, t),
            None,
        );
        close(drawn.rotation_deg.2, own.rotation_deg.2);
        drawn
    }

    #[test]
    fn a_layer_is_drawn_along_its_path() {
        let moving = |l: &mut Layer| {
            l.transform.position_x = ramp(100.0);
            l.transform.position_y = ramp(100.0);
            l.transform.rotation = Property::fixed(10.0);
        };
        assert_eq!(placed(moving, 1.0).rotation_deg, (0.0, 0.0, 10.0));
        let along = placed(
            |l| {
                moving(l);
                l.transform.orient = Orient::AlongPath;
            },
            1.0,
        );
        close(along.rotation_deg.2, 55.0);
    }

    #[test]
    fn a_layer_is_drawn_towards_the_camera() {
        let off_side = |l: &mut Layer| {
            l.switches.three_d = true;
            l.transform.position_x = Property::fixed(5000.0);
            l.transform.orient = Orient::TowardsCamera;
        };
        let p = placed(off_side, 1.0);
        let z = lumit_core::camera::forward(p.rotation_deg);
        assert!(z.0 > 0.5, "turned away from the camera: {z:?}");
        close(z.1.abs().min(1.0), z.1.abs());
    }
}
