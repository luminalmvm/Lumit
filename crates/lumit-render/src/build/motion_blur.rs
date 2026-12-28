use std::cell::{OnceCell, RefCell};
use std::sync::Arc;

use glam::{Mat4, Vec4};
use lumit_core::expression::ExpressionContext;
use lumit_core::group::retime::GroupClocks;
use lumit_core::model::{CameraPose, Composition, Document, Layer, MotionBlur};
use lumit_gpu::composite::{camera_frame, concat_place, place_matrix, MbSample};

type Place = [[f32; 4]; 4];

pub(super) struct Through<'a> {
    pub(super) comp: &'a Composition,
    pub(super) layer: &'a Layer,
    pub(super) nested: &'a Composition,
    pub(super) context: &'a Arc<ExpressionContext>,
    pub(super) clocks: &'a GroupClocks<'a>,
    pub(super) t: f64,
    pub(super) parent: Place,
    pub(super) out: Option<&'a Through<'a>>,
}

fn along(path: &[&Through<'_>], start: usize, moment: f64) -> (Option<Place>, f64, bool) {
    let mut time = moment;
    let mut pre = None;
    let mut moving = false;
    for (i, step) in path.iter().enumerate() {
        let live = i >= start;
        let place = if live && step.enabled() {
            let ctx = timed(step.context, time);
            super::world_placement(step.comp, step.layer, time, ctx)
        } else {
            step.parent
        };
        moving |= place != step.parent;
        pre = Some(pre.map_or(place, |p| concat_place(p, place)));
        if live {
            let lt = step.clocks.local_time(step.layer, time);
            time = lumit_core::model::nested_source_time(step.layer, step.nested, lt);
        }
    }
    (pre, time, moving)
}

pub(super) fn swept(
    comp: &Composition,
    layer: &Layer,
    t: f64,
    context: &Arc<ExpressionContext>,
    clocks: &GroupClocks<'_>,
    through: Option<&Through<'_>>,
) -> Option<[(CameraPose, Mat4); 2]> {
    if !layer.switches.motion_blur || !active(comp.motion_blur) {
        return None;
    }
    let path = through.map(Through::path).unwrap_or_default();
    let start = path.iter().position(|step| step.enabled());
    let (open, camera) = match (start, path.first()) {
        (Some(i), Some(shot)) => (
            (path[i].comp, path[i].t),
            Camera::new(shot.comp, shot.t, &shot.context.document),
        ),
        (None, Some(shot)) => (
            (comp, t),
            Camera::new(shot.comp, shot.t, &shot.context.document),
        ),
        _ => ((comp, t), Camera::new(comp, t, &context.document)),
    };
    let seen = path.is_empty() || start == Some(0);
    let stays = lumit_core::fx::effects::particulate::stays::layer_stays(layer);
    let at = |moment: f64| {
        let (pre, time, _) = match start {
            Some(i) => along(&path, i, moment),
            None => along(&path, path.len(), moment),
        };
        let ctx = timed(context, time);
        let own = placed(&drawn(layer, time, context, clocks));
        let (own, parents) = if stays {
            (Mat4::IDENTITY, None)
        } else {
            let parents = super::parent_world_placement(comp, layer, time, ctx);
            (own, parents)
        };
        let place = [pre, parents]
            .into_iter()
            .flatten()
            .fold(Mat4::IDENTITY, |m, p| m * Mat4::from_cols_array_2d(&p));
        let pose = if seen {
            camera.now(moment, !path.is_empty())
        } else {
            camera.frame
        };
        (pose, place * own)
    };
    let (pose, place) = at(open.1);
    let ends = ends_of(open.0).map(|off| at(open.1 + off));
    let still = ends.iter().all(|(c, p)| {
        *p == place && c.position == pose.position && c.rotation_deg == pose.rotation_deg
    });
    let back = place.inverse();
    (!still && back.is_finite()).then(|| {
        ends.map(|(end, p)| {
            let end = CameraPose {
                position: end.position,
                rotation_deg: end.rotation_deg,
                ..camera.frame
            };
            (end, p * back)
        })
    })
}

impl<'a> Through<'a> {
    fn path(&'a self) -> Vec<&'a Through<'a>> {
        let mut path: Vec<_> = std::iter::successors(Some(self), |step| step.out).collect();
        path.reverse();
        path
    }
}

impl Through<'_> {
    fn enabled(&self) -> bool {
        self.layer.switches.motion_blur && active(self.comp.motion_blur)
    }

    pub(super) fn samples(
        &self,
        comp: &Composition,
        layer: &Layer,
        t: f64,
        natural: (f32, f32),
        context: &Arc<ExpressionContext>,
        clocks: &GroupClocks<'_>,
    ) -> Vec<MbSample> {
        if !eligible(layer) {
            return Vec::new();
        }
        let path = self.path();
        let own = active(comp.motion_blur);
        let inner = || {
            if !own {
                return Vec::new();
            }
            let seen = layer
                .switches
                .three_d
                .then(|| Camera::new(comp, t, &context.document));
            let mut copies = sample(comp, natural, |offset| {
                let time = t + offset;
                let mut copy = drawn(layer, time, context, clocks);
                let ctx = timed(context, time);
                copy.pre = super::parent_world_placement(comp, layer, time, ctx);
                (
                    copy,
                    seen.as_ref().map_or(Mat4::IDENTITY, |cam| cam.projection),
                )
            });
            for copy in &mut copies {
                for step in path.iter().rev() {
                    copy.pre = copy.pre.map(|p| concat_place(step.parent, p));
                }
            }
            copies
        };
        let Some(start) = path.iter().position(|step| step.enabled()) else {
            return inner();
        };
        let shot = path[0];
        let three_d = layer.switches.three_d || path.iter().any(|step| step.layer.switches.three_d);
        let camera = three_d.then(|| Camera::new(shot.comp, shot.t, &shot.context.document));
        let mut moving = false;
        let copies = sample(path[start].comp, natural, |offset| {
            let moment = path[start].t + offset;
            let (pre, inside, away) = along(&path, start, moment);
            moving |= away;
            let mut time = inside;
            if !own {
                time = t;
            }
            let mut copy = drawn(layer, time, context, clocks);
            let parent = super::parent_world_placement(comp, layer, time, timed(context, time));
            copy.pre = match (pre, parent) {
                (Some(a), Some(b)) => Some(concat_place(a, b)),
                _ => pre.or(parent),
            };
            if let Some(camera) = &camera {
                if start == 0 {
                    moving |= camera.apply(&mut copy, moment, true);
                }
                (copy, camera.projection)
            } else {
                (copy, Mat4::IDENTITY)
            }
        });
        if moving {
            copies
        } else {
            inner()
        }
    }
}

fn ends_of(comp: &Composition) -> [f64; 2] {
    let frame = 1.0 / comp.frame_rate.fps().max(1.0);
    let opens = comp.motion_blur.shutter_phase / 360.0 * frame;
    [
        opens,
        opens + comp.motion_blur.shutter_angle / 360.0 * frame,
    ]
}

fn active(blur: MotionBlur) -> bool {
    blur.enabled && blur.samples >= 2
}

fn timed(context: &Arc<ExpressionContext>, comp_time: f64) -> Arc<ExpressionContext> {
    Arc::new(ExpressionContext {
        comp_time,
        ..(**context).clone()
    })
}

fn drawn(
    layer: &Layer,
    t: f64,
    context: &Arc<ExpressionContext>,
    clocks: &GroupClocks<'_>,
) -> MbSample {
    let context = timed(context, clocks.comp_time(layer.id, t));
    super::drawn(layer, clocks.local_time(layer, t), &context)
}

fn eligible(layer: &Layer) -> bool {
    layer.switches.motion_blur
        && !lumit_core::extrude::draws_mesh(layer)
        && !crate::realise::scene::in_scene(layer)
        && crate::plan::draft_scale().is_none()
}

pub(super) struct Camera<'a> {
    comp: &'a Composition,
    doc: &'a Arc<Document>,
    poses: RefCell<Vec<(u64, CameraPose)>>,
    held: Option<&'a Layer>,
    frame: CameraPose,
    projection: Mat4,
}

impl<'a> Camera<'a> {
    fn new(comp: &'a Composition, t: f64, doc: &'a Arc<Document>) -> Self {
        let frame = crate::track::camera_pose(doc, comp, t);
        Self {
            comp,
            doc,
            poses: RefCell::default(),
            held: comp.active_camera(t),
            frame,
            projection: crate::export::camera_mat(comp.width, comp.height, frame),
        }
    }

    fn now(&self, t: f64, collapsed: bool) -> CameraPose {
        let asked = t.to_bits();
        let found = self.poses.borrow().iter().find(|p| p.0 == asked).copied();
        found.filter(|_| !collapsed).map_or_else(
            || {
                let pose = self.pose_at(t, collapsed);
                if !collapsed {
                    self.poses.borrow_mut().push((asked, pose));
                }
                pose
            },
            |(_, pose)| pose,
        )
    }

    fn pose_at(&self, t: f64, collapsed: bool) -> CameraPose {
        let doc = self.doc;
        self.held
            .and_then(|cam| {
                lumit_core::track::camera_pose_of(doc, self.comp, cam, t, &crate::track::Store)
            })
            .map_or_else(
                || {
                    if collapsed {
                        self.frame
                    } else {
                        crate::track::camera_pose(doc, self.comp, t)
                    }
                },
                |linked| linked.pose,
            )
    }

    fn apply(&self, copy: &mut MbSample, t: f64, collapsed: bool) -> bool {
        let now = self.now(t, collapsed);
        if !moved(&self.frame, &now) {
            return false;
        }
        let w = self.comp.width as f32;
        let h = self.comp.height as f32;
        let view = |p: &CameraPose| {
            camera_frame(
                w,
                h,
                self.frame.zoom as f32,
                vec3(p.position),
                vec3(p.rotation_deg),
            )
        };
        let mut change = view(&self.frame).inverse();
        if collapsed && self.frame.zoom != now.zoom {
            let ratio = (now.zoom.max(1.0) / self.frame.zoom.max(1.0)) as f32;
            let centre = glam::vec3(w * 0.5, h * 0.5, 0.0);
            change *= Mat4::from_translation(centre)
                * Mat4::from_scale(glam::vec3(ratio, ratio, 1.0))
                * Mat4::from_translation(-centre);
        }
        let pre = copy
            .pre
            .map_or(Mat4::IDENTITY, |m| Mat4::from_cols_array_2d(&m));
        copy.pre = Some((change * view(&now) * pre).to_cols_array_2d());
        true
    }
}

/// Where `layer` is at each moment of the open shutter around comp time
/// `t_comp`, as the copies its blur is drawn from. Empty, so the layer draws
/// once as it is, unless the comp master and the layer's own switch are on,
/// `samples` is at least 2 and the picture moves at all.
///
/// The count follows the motion, as After Effects' adaptive samples do. The
/// comp's `samples` copies come first. When the layer's corners travel further
/// than that many pixels across the shutter, it is drawn at enough moments to
/// put the copies about a pixel apart, up to the comp's `limit`. Its parents
/// and, for a 3D layer, the camera move the copies too. Shared by every caller
/// of the one comp walk, so the Viewer and export smear alike.
pub(super) fn samples<'a>(
    comp: &'a Composition,
    layer: &Layer,
    t_comp: f64,
    natural: (f32, f32),
    context: &Arc<ExpressionContext>,
    clocks: &GroupClocks<'_>,
    (doc, lens): (&'a Arc<Document>, &OnceCell<Camera<'a>>),
) -> Vec<MbSample> {
    if !eligible(layer) || !active(comp.motion_blur) {
        return Vec::new();
    }
    let camera = layer
        .switches
        .three_d
        .then(|| lens.get_or_init(|| Camera::new(comp, t_comp, doc)));
    sample(comp, natural, |offset| {
        let t = t_comp + offset;
        let mut copy = drawn(layer, t, context, clocks);
        copy.pre = super::parent_world_placement(comp, layer, t, timed(context, t));
        let seen = camera.map_or(Mat4::IDENTITY, |cam| {
            cam.apply(&mut copy, t, false);
            cam.projection
        });
        (copy, seen)
    })
}

fn sample(
    comp: &Composition,
    natural: (f32, f32),
    mut at: impl FnMut(f64) -> (MbSample, Mat4),
) -> Vec<MbSample> {
    let blur = comp.motion_blur;
    let first = blur.sample_offsets();
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let mut copies_at = |offsets: &[f64]| -> Vec<(MbSample, Mat4)> {
        offsets
            .iter()
            .map(|off| {
                let (copy, mut seen) = at(off * dt);
                if let Some(pre) = copy.pre {
                    seen *= Mat4::from_cols_array_2d(&pre);
                }
                (copy, seen * placed(&copy))
            })
            .collect()
    };
    let copies = copies_at(&first);
    // The midpoint copies span all but one slice of the shutter.
    let n = first.len() as f64;
    let travel = travel(&copies, natural) * n / (n - 1.0);
    if travel == 0.0 {
        return Vec::new();
    }
    let wanted = blur.samples_for(travel);
    let copies = if wanted as usize == first.len() {
        copies
    } else {
        copies_at(&blur.offsets(wanted))
    };
    copies.into_iter().map(|(copy, _)| copy).collect()
}

fn placed(copy: &MbSample) -> Mat4 {
    Mat4::from_cols_array_2d(&place_matrix(
        copy.position,
        copy.anchor,
        copy.scale,
        copy.rotation_deg,
        copy.z,
        copy.rotation_x_deg,
        copy.rotation_y_deg,
    ))
}

fn vec3(v: (f64, f64, f64)) -> (f32, f32, f32) {
    (v.0 as f32, v.1 as f32, v.2 as f32)
}

fn moved(a: &CameraPose, b: &CameraPose) -> bool {
    (a.zoom, a.position, a.rotation_deg) != (b.zoom, b.position, b.rotation_deg)
}

/// How far the layer's corners travel on the picture from copy to copy, in
/// comp pixels, the furthest corner each step.
fn travel(copies: &[(MbSample, Mat4)], natural: (f32, f32)) -> f64 {
    let corners = [
        (0.0, 0.0),
        (natural.0, 0.0),
        (0.0, natural.1),
        (natural.0, natural.1),
    ];
    let seen = |m: &Mat4, (x, y): (f32, f32)| {
        let p = *m * Vec4::new(x, y, 0.0, 1.0);
        // A corner behind the eye has no place on the picture.
        (p.w > 1e-3).then(|| (p.x / p.w, p.y / p.w))
    };
    copies
        .windows(2)
        .map(|pair| {
            corners
                .iter()
                .filter_map(|&c| {
                    let (a, b) = (seen(&pair[0].1, c)?, seen(&pair[1].1, c)?);
                    Some(f64::from((b.0 - a.0).hypot(b.1 - a.1)))
                })
                .fold(0.0, f64::max)
        })
        .sum()
}

#[cfg(test)]
pub(crate) fn copies(
    comp: &Composition,
    layer: &Layer,
    t: f64,
    context: Arc<ExpressionContext>,
) -> usize {
    let lens = (&context.document, &OnceCell::new());
    let clocks = GroupClocks::new(comp);
    samples(comp, layer, t, (10.0, 10.0), &context, &clocks, lens).len()
}
