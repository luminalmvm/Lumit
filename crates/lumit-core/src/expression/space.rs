//! Where a layer's points are: in its own pixels, in the comp's 3D space, and
//! on the picture. What `toComp`, `fromComp`, `toWorld` and `fromWorld` read in
//! both languages.
//!
//! It is the compositor's placement worked in `f64`, through the same parent
//! walk ([`crate::model::parent_placements`]), and a 3D layer seen through the
//! active camera ([`crate::camera::project_depth`]). A 2D layer is never seen
//! through the camera, so on the picture it is its placement with z dropped.

use std::cell::RefCell;
use std::sync::Arc;

use uuid::Uuid;

use crate::anim::Property;
use crate::camera::{self, Place};
use crate::expression::{ExpressionContext, OnLayer};
use crate::group::retime::GroupClocks;
use crate::model::parent_placement::parent_placement;
use crate::model::{CameraPose, Composition, Document, Layer};

type P3 = (f64, f64, f64);

thread_local! {
    /// The layers whose placement is being worked out on this thread. A
    /// position that asks where its own layer is would otherwise ask again
    /// for every property it reads, which doubles at each level. Nothing may
    /// hand work to another thread while an entry is held, or that thread's
    /// frame would see it.
    static WALKING: RefCell<Vec<Uuid>> = const { RefCell::new(Vec::new()) };
}

struct Walking;

impl Drop for Walking {
    fn drop(&mut self) {
        WALKING.with(|walking| walking.borrow_mut().pop());
    }
}

pub(crate) struct Space {
    pub(crate) world: Place,
    /// The camera a 3D layer is seen through, the default one with no camera
    /// layer, and the comp's size. `None` for a 2D layer.
    camera: Option<(CameraPose, f64, f64)>,
    three_d: bool,
    /// How many layers were read to place it, for the step budget.
    pub(crate) cost: u32,
}

/// `layer`'s spaces at comp time `t`, with each property read by `read`.
///
/// A layer already being placed further up this thread is placed again from
/// the numbers under its expressions, as After Effects reads a property that
/// refers to itself.
pub(crate) fn space(
    context: &ExpressionContext,
    comp: &Composition,
    layer: &Layer,
    at: &dyn Fn(&Layer) -> f64,
    read: &dyn Fn(&Layer, &Property) -> f64,
) -> Space {
    let doc = &context.document;
    let t = at(layer);
    let above = WALKING.with(|walking| {
        let mut walking = walking.borrow_mut();
        let above = walking.iter().filter(|id| **id == layer.id).count();
        walking.push(layer.id);
        above
    });
    let _walking = Walking;
    let _art = if above > 1 {
        OnLayer::none()
    } else {
        let own = ExpressionContext {
            comp: Some(comp.id),
            layer: Some(layer.id),
            comp_time: t,
            ..context.increase_depth()
        };
        OnLayer::at(
            Arc::new(own),
            crate::time::layer_time(t, layer.start_offset.0),
        )
    };
    let plain =
        |l: &Layer, p: &Property| underneath(p, crate::time::layer_time(at(l), l.start_offset.0));
    let read: &dyn Fn(&Layer, &Property) -> f64 = if above > 0 { &plain } else { read };
    // The compositor's own walk, so a point lands where the picture has it:
    // 2D parents flat, a camera or light parent aimed and with no anchor or
    // scale, a solved camera on its solve.
    let solves = crate::track::solve_store().map(|store| (doc, store));
    let mut world = crate::orient::placed_in(comp, layer, t, read, solves).place();
    let mut cost = 1u32;
    for id in crate::model::layer_parent_chain(comp, layer.id) {
        if let Some(parent) = comp.layers.iter().find(|l| l.id == id) {
            let place = parent_placement(comp, parent, at(parent), read, solves).place();
            world = world.within(&place);
            cost = cost.saturating_add(1);
        }
    }
    let three_d = layer.is_3d();
    let (width, height) = (f64::from(comp.width), f64::from(comp.height));
    let camera = three_d.then(|| {
        let pose = crate::track::active_camera_pose(doc, comp, t)
            .unwrap_or_else(|| camera::default_pose(width, height));
        (pose, width, height)
    });
    Space {
        world,
        camera,
        three_d,
        cost,
    }
}

/// What a property holds under any expression on it: the number the
/// expression was put on, or its keys at layer time `lt`.
fn underneath(property: &Property, lt: f64) -> f64 {
    property.underneath(lt).unwrap_or(0.0)
}

pub(crate) fn clock(
    comp: &Composition,
    reader: Option<Uuid>,
    t: f64,
) -> impl Fn(&Layer) -> f64 + '_ {
    let clocks = GroupClocks::new(comp);
    move |l| clocks.comp_time_from(reader, l.id, t)
}

/// Reads a property as the renderer does: at its layer's own time, with any
/// expression on it run for that layer, in its comp, a level deeper.
pub(crate) fn reader<'a>(
    context: &'a ExpressionContext,
    comp: Uuid,
    at: impl Fn(&Layer) -> f64 + 'a,
) -> impl Fn(&Layer, &Property) -> f64 + 'a {
    move |layer, property| {
        let t = at(layer);
        let lt = crate::time::layer_time(t, layer.start_offset.0);
        if !property.animation.has_expression() {
            return property.value_at(lt);
        }
        property.value_at_with_context(
            lt,
            Arc::new(ExpressionContext {
                comp: Some(comp),
                layer: Some(layer.id),
                comp_time: t,
                ..context.increase_depth()
            }),
        )
    }
}

impl Space {
    fn to_world(&self, p: P3) -> P3 {
        self.world.point(p)
    }

    fn world_to_layer(&self, p: P3) -> Option<P3> {
        Some(self.world.invert()?.point(p))
    }

    /// On the picture. A 3D layer's third number is After Effects' own,
    /// `zoom · (1 − 1/z)` with `z` how far ahead of the eye along the view
    /// ([`camera::project_depth`]), and plain z with no camera. A 2D layer's
    /// is nought.
    pub(crate) fn to_comp(&self, p: P3) -> P3 {
        let w = self.world.point(p);
        match &self.camera {
            Some((pose, width, height)) => camera::project_depth(pose, *width, *height, w),
            None => (w.0, w.1, 0.0),
        }
    }

    /// Back off the picture. A third number of nought, or none, is one pixel
    /// ahead of the eye, as in After Effects. A 2D layer ignores it, since all
    /// of it is on the comp's plane.
    fn comp_to_layer(&self, p: P3) -> Option<P3> {
        Some(match &self.camera {
            Some((pose, width, height)) => self
                .world
                .invert()?
                .point(camera::unproject(pose, *width, *height, p)),
            None => self.flat_to_layer(p)?,
        })
    }

    /// The point on the layer's own plane that the picture shows at `p`: where
    /// the line from the eye through it meets the layer. `None` when the layer
    /// is seen edge on.
    fn comp_to_surface(&self, p: P3) -> Option<P3> {
        let Some((pose, width, height)) = &self.camera else {
            return self.flat_to_layer(p);
        };
        let back = self.world.invert()?;
        let eye = back.point(pose.position);
        let far = back.point(camera::unproject(pose, *width, *height, (p.0, p.1, 0.0)));
        let along = sub(far, eye);
        if along.2.abs() < 1e-12 {
            return None;
        }
        let k = -eye.2 / along.2;
        Some((eye.0 + along.0 * k, eye.1 + along.1 * k, 0.0))
    }

    /// The flat part of the placement, the one the 2D draw uses, undone.
    fn flat_to_layer(&self, p: P3) -> Option<P3> {
        let (m, t) = (&self.world.m, self.world.t);
        let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let (x, y) = (p.0 - t.0, p.1 - t.1);
        Some((
            (m[1][1] * x - m[0][1] * y) / det,
            (m[0][0] * y - m[1][0] * x) / det,
            0.0,
        ))
    }

    /// Through a camera After Effects carries a direction the way a surface's
    /// facing is carried, by the inverse transpose of its whole projection,
    /// so the third number says whether the layer faces the eye. Here `n` is
    /// the layer in the camera's frame and `b` where its origin sits there.
    fn to_comp_vec(&self, v: P3) -> Option<P3> {
        let Some((pose, _, _)) = &self.camera else {
            return Some(sub(self.to_comp(v), self.to_comp((0.0, 0.0, 0.0))));
        };
        let n = self.world.within(&camera::eye_frame(pose));
        let back = n.invert()?.m;
        let at = |c: usize| back[0][c] * v.0 + back[1][c] * v.1 + back[2][c] * v.2;
        let u = (at(0), at(1), at(2));
        let b = n.t;
        Some((u.0, u.1, b.0 * u.0 + b.1 * u.1 + b.2 * u.2))
    }

    /// After Effects' way back is the projection's own transpose, which is
    /// not quite the inverse of [`Self::to_comp_vec`].
    fn comp_vec_to_layer(&self, v: P3) -> Option<P3> {
        if let Some((pose, width, height)) = &self.camera {
            let m = self.world.within(&camera::eye_frame(pose)).m;
            let z = pose.zoom.max(1e-9);
            let q = (v.0, v.1, v.2 + (v.0 * width + v.1 * height) * 0.5 / z);
            let at = |c: usize| m[0][c] * q.0 + m[1][c] * q.1 + m[2][c] * q.2;
            return Some((at(0), at(1), at(2)));
        }
        let origin = self.to_comp((0.0, 0.0, 0.0));
        let at = (origin.0 + v.0, origin.1 + v.1, origin.2 + v.2);
        Some(sub(self.comp_to_layer(at)?, self.comp_to_layer(origin)?))
    }

    fn to_world_vec(&self, v: P3) -> P3 {
        self.world.vector(v)
    }

    fn world_vec_to_layer(&self, v: P3) -> Option<P3> {
        Some(self.world.invert()?.vector(v))
    }
}

/// Where `from`'s anchor is in `into`'s own pixels at comp time `t`: what a
/// text animator's Proximity selector measures its letters from. `None` when
/// `into` is scaled to nothing.
pub(crate) fn anchor_in(
    doc: &Arc<Document>,
    comp: &Composition,
    from: &Layer,
    into: &Layer,
    t: f64,
) -> Option<(f64, f64)> {
    let context = ExpressionContext {
        document: doc.clone(),
        comp: Some(comp.id),
        layer: Some(into.id),
        comp_time: t,
        current_depth: 0,
        inputs: None,
    };
    let clocks = GroupClocks::new(comp);
    let at = |l: &Layer| clocks.comp_time(l.id, t);
    let read = reader(&context, comp.id, at);
    let tr = &from.transform;
    let anchor = (
        read(from, &tr.anchor_x),
        read(from, &tr.anchor_y),
        read(from, &tr.anchor_z),
    );
    let world = space(&context, comp, from, &at, &read).to_world(anchor);
    let p = space(&context, comp, into, &at, &read).world_to_layer(world)?;
    (p.0.is_finite() && p.1.is_finite()).then_some((p.0, p.1))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    ToComp,
    FromComp,
    ToWorld,
    FromWorld,
    ToCompVec,
    FromCompVec,
    ToWorldVec,
    FromWorldVec,
    FromCompToSurface,
}

impl Space {
    /// `p`, of which `given` numbers were given, carried `way`. Three numbers
    /// come out of world space and off a 3D layer, two off its surface, and as
    /// many as went in off a 2D layer. `None` for a layer scaled to nothing,
    /// or seen edge on from its surface.
    pub(crate) fn carry(&self, way: Way, p: P3, given: usize) -> Option<Vec<f64>> {
        let out = match way {
            Way::ToComp => self.to_comp(p),
            Way::FromComp => self.comp_to_layer(p)?,
            Way::ToWorld => self.to_world(p),
            Way::FromWorld => self.world_to_layer(p)?,
            Way::ToCompVec => self.to_comp_vec(p)?,
            Way::FromCompVec => self.comp_vec_to_layer(p)?,
            Way::ToWorldVec => self.to_world_vec(p),
            Way::FromWorldVec => self.world_vec_to_layer(p)?,
            Way::FromCompToSurface => self.comp_to_surface(p)?,
        };
        let world = matches!(
            way,
            Way::ToWorld | Way::FromWorld | Way::ToWorldVec | Way::FromWorldVec
        );
        let len = if way == Way::FromCompToSurface {
            2
        } else if world || self.three_d {
            3
        } else {
            given.clamp(2, 3)
        };
        Some([out.0, out.1, out.2].into_iter().take(len).collect())
    }
}

fn sub(a: P3, b: P3) -> P3 {
    (a.0 - b.0, a.1 - b.1, a.2 - b.2)
}
