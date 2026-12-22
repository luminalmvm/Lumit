//! Particulate's particles in the comp's 3D scene. The builder hands the
//! effect its layer's place in the comp, the realiser tells it how the frame
//! is seen and what 3D layers are in the way, and the picture it draws comes
//! back with one over clip w at each pixel, so the compositor can join it with
//! the 3D layers by depth as it joins a model.

use super::Realiser;
use crate::draw::{CompLayerDraw, DrawSource};
use lumit_core::fx::effects::particulate::rows::is_scene;
use lumit_core::fx::effects::particulate::Particulate;
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::{CameraPose, Composition, Document, EffectInstance, EffectValue, Layer};
use lumit_gpu::fx::phys_map::OwnLight;
use lumit_gpu::mesh::ModelPicture;
use std::cell::RefCell;
use std::sync::Arc;

pub(crate) mod depth_in_scene;
pub(crate) mod depth_points;

#[derive(Clone)]
pub(super) struct Frame {
    comp: (u32, u32),
    render_scale: f32,
    camera: CameraPose,
    /// Clip w of the nearest of the other 3D layers in its run, less `near`,
    /// which keeps the half floats it is laid in fine where the particles are.
    occluder: Option<wgpu::Texture>,
    near: f32,
    carried: Carried,
    natural: (f32, f32),
    place: Option<glam::Mat4>,
    /// Its anti-aliasing, lights and Material options, which a model drawn as
    /// its particles takes.
    samples: u32,
    lights: Vec<lumit_gpu::fx::lighting::LightingLight>,
    material: lumit_gpu::fx::lighting::LightingMaterial,
}

struct Joined {
    /// One over clip w at each pixel.
    depth: wgpu::Texture,
    /// The emitter in comp pixels, where the run is sorted by.
    middle: glam::Vec3,
    plane: Option<Plane>,
    own: OwnLight,
}

pub(super) type Laid = (wgpu::Texture, OwnLight);

pub(crate) type Plane = ([[f32; 4]; 3], (u32, u32));

/// The picture a layer's source and effects came to, how much they grew it,
/// and a model's depth ([`Realiser::layer_picture`]).
type Picture = (wgpu::Texture, (f32, f32), Option<wgpu::Texture>);

pub(super) struct Made {
    picture: Picture,
    joined: Option<Joined>,
}

impl Made {
    pub(super) fn reuse(self) -> Picture {
        PENDING.with(|p| p.replace(self.joined));
        self.picture
    }
}

thread_local! {
    // The frame being realised, innermost last.
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    // What the last Particulate in the scene drew, until its layer claims it.
    static PENDING: RefCell<Option<Joined>> = const { RefCell::new(None) };
}

/// `d`, spliced out of a collapsed precomp by `outer`, keeps what it draws in the
/// scene on the plane the precomp went to, seen from `comp`'s camera.
pub(crate) fn collapsed(
    d: &mut CompLayerDraw,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    outer: [[f32; 4]; 4],
    t: f64,
) {
    let Some(carried) = d.in_scene.as_mut() else {
        return;
    };
    let outer = glam::Mat4::from_cols_array_2d(&outer);
    carried.outer = Some(outer * carried.outer.unwrap_or(glam::Mat4::IDENTITY));
    if let Some(rays) = carried.rays.as_mut() {
        rays.spliced(doc, comp, layer, outer.as_dmat4(), t);
    }
}

#[derive(Clone, Default)]
pub struct Carried {
    /// How long the shutter stays open, in seconds, when the layer blurs,
    /// and when it opens, from now.
    pub shutter: f32,
    pub opens: f32,
    /// The triangles a Layer emitter on a Model layer gives birth on, in that
    /// layer's own pixels: three corners each, the first carrying in w the
    /// area of every triangle up to and including it.
    pub surface: Option<Arc<[[f32; 4]]>>,
    /// The model its Sprite layer names, drawn at each particle, and that
    /// model's space to a box a pixel across about nought.
    pub shape: Option<(Arc<lumit_scene::ModelScene>, glam::Mat4)>,
    pub rays: Option<depth_points::Rays>,
    /// The collapsed precomps' placements it was spliced out through, which its
    /// own placement doesn't know about.
    pub outer: Option<glam::Mat4>,
    pub swept: Option<[(CameraPose, glam::Mat4); 2]>,
}

pub(crate) fn own_light(e: &EffectInstance) -> OwnLight {
    let dust = lumit_core::fx::phys::material::DUST;
    let waits = matches!(e.param("material"), Some(EffectValue::Choice(m)) if *m == dust)
        && !matches!(e.param("composition_lights"), Some(EffectValue::Bool(true)));
    if waits {
        OwnLight::None
    } else {
        OwnLight::All
    }
}

fn swept(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    t_comp: f64,
    times: [f64; 2],
) -> Option<[(CameraPose, glam::Mat4); 2]> {
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    let held = comp.active_camera(t_comp);
    let at = |t: f64| {
        let context = lumit_core::model::comp_context(doc, comp, t);
        let own = drawn_place(&crate::placement::drawn(
            layer,
            clocks.local_time(layer, t),
            &context,
        ));
        let place = crate::placement::parent_world_placement(comp, layer, t, context)
            .map_or(own, |pre| glam::Mat4::from_cols_array_2d(&pre) * own);
        let pose = held
            .and_then(|cam| {
                lumit_core::track::camera_pose_of(doc, comp, cam, t, &crate::track::Store)
            })
            .map_or_else(|| crate::track::camera_pose(doc, comp, t), |seen| seen.pose);
        (pose, place)
    };
    let (camera, place) = at(t_comp);
    let ends = times.map(at);
    let still = ends.iter().all(|(c, p)| {
        *p == place && c.position == camera.position && c.rotation_deg == camera.rotation_deg
    });
    let back = place.inverse();
    (!still && back.is_finite()).then(|| {
        ends.map(|(pose, p)| {
            let pose = CameraPose {
                position: pose.position,
                rotation_deg: pose.rotation_deg,
                ..camera
            };
            (pose, p * back)
        })
    })
}

#[must_use]
pub fn in_scene(layer: &Layer) -> bool {
    layer.switches.three_d && layer.effects.iter().any(is_scene)
}

pub(crate) fn carried(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    t_comp: f64,
    source_frame: i64,
) -> Option<Carried> {
    if !in_scene(layer) {
        return None;
    }
    let blurs = layer.switches.motion_blur && !comp.motion_blur.sample_offsets().is_empty();
    let frame = 1.0 / comp.frame_rate.fps().max(1.0);
    let open = comp.motion_blur.shutter_angle / 360.0 * frame;
    let opens = comp.motion_blur.shutter_phase / 360.0 * frame;
    let times = [t_comp + opens, t_comp + opens + open];
    Some(Carried {
        shutter: if blurs { open as f32 } else { 0.0 },
        opens: opens as f32,
        swept: blurs
            .then(|| swept(doc, comp, layer, t_comp, times))
            .flatten(),
        surface: surface(doc, comp, layer),
        shape: shape(doc, comp, layer),
        rays: depth_points::rays(doc, comp, layer, t_comp, source_frame),
        outer: None,
    })
}

/// The surface `layer`'s Particulate in the scene gives birth on, in px@comp.
pub(crate) fn surface_of(
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
) -> Option<Arc<[[f32; 4]]>> {
    in_scene(layer).then(|| surface(doc, comp, layer)).flatten()
}

const MAX_SURFACE: usize = 1 << 20;

/// The surface `layer`'s Particulate in the scene gives birth on, when its
/// Layer emitter is a Model layer, where that model is in its own layer.
fn surface(doc: &Document, comp: &Composition, layer: &Layer) -> Option<Arc<[[f32; 4]]>> {
    let e = layer.effects.iter().find(|e| is_scene(e))?;
    let src = emitter_layer(comp, e)?;
    let lumit_core::model::LayerKind::Model { item, settings } = &src.kind else {
        return None;
    };
    let scene = crate::model::scene(doc, *item)?;
    let comp_size = (comp.width as f32, comp.height as f32);
    let to_layer = crate::model::model_to_comp(settings, &scene.bounds, comp_size);
    let to_layer = glam::Mat4::from_cols_array_2d(&to_layer);
    let mut out = Vec::new();
    let mut total = 0.0;
    for (k, node) in scene.nodes.iter().enumerate() {
        let Some(mesh) = node.mesh.and_then(|m| scene.meshes.get(m)) else {
            continue;
        };
        let at = to_layer * scene.node_world(k);
        for p in &mesh.primitives {
            let corner = |i: &u32| {
                let v = p.positions.get(*i as usize)?;
                Some(at.transform_point3(glam::Vec3::from(*v)))
            };
            for tri in p.indices.chunks_exact(3).take(MAX_SURFACE - out.len() / 3) {
                let (Some(a), Some(b), Some(c)) =
                    (corner(&tri[0]), corner(&tri[1]), corner(&tri[2]))
                else {
                    continue;
                };
                total += (b - a).cross(c - a).length() * 0.5;
                out.extend([a.extend(total), b.extend(0.0), c.extend(0.0)].map(|v| v.to_array()));
            }
        }
    }
    (total > 0.0).then(|| out.into())
}

/// The model `layer`'s Particulate in the scene draws as each particle, when
/// it is in Sprite mode and its Sprite layer is a Model layer, and that model's
/// space to a box a pixel across about nought, its up axis as its layer has it.
fn shape(
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
) -> Option<(Arc<lumit_scene::ModelScene>, glam::Mat4)> {
    let e = layer.effects.iter().find(|e| is_scene(e))?;
    // A ready-made Sprite shape is a picture, never the model.
    let layer_sprite = matches!(e.param("sprite_shape"), None | Some(EffectValue::Choice(0)));
    let src = (layer_sprite && matches!(e.param("mode"), Some(EffectValue::Choice(1))))
        .then(|| e.layer_ref("sprite_layer"))
        .flatten()
        .and_then(|id| comp.layers.iter().find(|l| l.id == id))?;
    let lumit_core::model::LayerKind::Model { item, settings } = &src.kind else {
        return None;
    };
    let scene = crate::model::scene(doc, *item)?;
    let comp_size = (comp.width as f32, comp.height as f32);
    let m = crate::model::model_to_comp(settings, &scene.bounds, comp_size);
    let m = glam::Mat4::from_cols_array_2d(&m);
    let lo = m.transform_point3(scene.bounds.min.into());
    let hi = m.transform_point3(scene.bounds.max.into());
    let across = (hi - lo).abs().max_element();
    let unit = glam::Mat4::from_scale(glam::Vec3::splat(1.0 / across))
        * glam::Mat4::from_translation(-(lo + hi) / 2.0)
        * m;
    (across > 0.0).then_some((scene, unit))
}

fn emitter_layer<'a>(comp: &'a Composition, e: &EffectInstance) -> Option<&'a Layer> {
    matches!(e.param("shape"), Some(EffectValue::Choice(9)))
        .then(|| e.layer_ref("emitter_layer"))
        .flatten()
        .and_then(|id| comp.layers.iter().find(|l| l.id == id))
}

pub(crate) fn is_scene_op(op: &lumit_core::fx::params::ResolvedFx<'_>) -> bool {
    let name = op.def.schema().match_name;
    name == lumit_core::planes::DEPTH_POINTS
        || name == lumit_core::fx::effects::depth_in_scene::DEPTH_IN_SCENE
        || name == <Particulate as EffectMetadata>::SCHEMA.match_name
            && Particulate::read(op.params).in_scene
}

fn plate(l: &CompLayerDraw) -> bool {
    l.fx.iter().any(|op| {
        op.def.schema().match_name == lumit_core::fx::effects::depth_in_scene::DEPTH_IN_SCENE
    })
}

pub(super) fn draws_in_scene(l: &CompLayerDraw) -> bool {
    l.three_d && l.fx.iter().any(|op| is_scene_op(&op))
}

/// What a Particulate in the scene is handed in place of the camera's
/// projection onto its plane: its layer's own pixels to comp pixels, the
/// placement's top three rows. `None` for any other effect, or on a 2D layer,
/// where the particles draw on the layer as before. A Layer emitter's particles
/// sit on the emitter layer's plane, stretched from this layer's frame to that
/// one's, so `size` gives each layer's own size.
pub(crate) fn placement(
    doc: &Arc<Document>,
    comp: &Composition,
    owner: Option<&Layer>,
    e: &EffectInstance,
    t_comp: f64,
    size: &dyn Fn(&Layer) -> Option<(f32, f32)>,
) -> Option<lumit_core::fx::points::Projection> {
    let owner = owner.filter(|o| o.switches.three_d && is_scene(e))?;
    let world = |l: &Layer| {
        let context = Arc::new(lumit_core::expression::ExpressionContext {
            document: doc.clone(),
            comp: Some(comp.id),
            layer: Some(l.id),
            comp_time: t_comp,
            current_depth: 0,
            inputs: None,
        });
        glam::Mat4::from_cols_array_2d(&crate::placement::world_placement(comp, l, t_comp, context))
    };
    let emitter = emitter_layer(comp, e);
    // A model's surface is already in its own layer's pixels.
    let model = emitter.filter(|l| matches!(l.kind, lumit_core::model::LayerKind::Model { .. }));
    let place = match emitter.zip(size(owner)).zip(emitter.and_then(size)) {
        Some(((src, (ow, oh)), (sw, sh))) if ow > 0.0 && oh > 0.0 => {
            world(src) * glam::Mat4::from_scale(glam::vec3(sw / ow, sh / oh, 1.0))
        }
        _ => match model {
            Some(model) => world(model),
            None if matches!(owner.kind, lumit_core::model::LayerKind::Mesh { .. }) => {
                let half = glam::vec3(comp.width as f32, comp.height as f32, 0.0) * -0.5;
                world(owner) * glam::Mat4::from_translation(half)
            }
            None => world(owner),
        },
    };
    let r = place.transpose().to_cols_array_2d();
    Some(lumit_core::fx::points::Projection {
        m: [r[0], r[1], r[2]],
    })
}

/// A Particulate in the scene, drawn through the frame's camera onto the whole
/// frame, with its distances left for its layer to claim. `None` when the
/// particles are not in the scene, or nothing is realising a frame to see them
/// in, and the effect draws on its layer as before. `op` is the effect's own,
/// its projection the layer's placement as [`placement`] made it, taken into
/// `raster` by `p`'s raster factor.
pub(crate) fn draw(
    fx: &lumit_gpu::fx::FxEngine,
    ctx: &lumit_gpu::GpuContext,
    src: &wgpu::Texture,
    raster: (u32, u32),
    sprite: Option<&wgpu::Texture>,
    op: &lumit_gpu::fx::particulate::ParticulateOp<'_>,
    p: Params<'_>,
) -> Option<wgpu::Texture> {
    let [x, y, z] = op.projection.filter(|_| Particulate::read(p).in_scene)?;
    let frame = FRAMES.with(|f| f.borrow().last().cloned())?;
    let (cw, ch) = frame.comp;
    let r = frame.render_scale.max(1e-6);
    // The placement as the builder made it, before the effect took it into
    // its raster as it would a projection onto its plane.
    let s = Particulate::px_scale_of(p).max(1e-6);
    let x = [x[0], x[1], x[2], x[3] / s];
    let y = [y[0], y[1], y[2], y[3] / s];
    let z = [z[0] * s, z[1] * s, z[2] * s, z[3]];
    let cam = crate::export::camera_mat(cw, ch, frame.camera);
    let place = glam::Mat4::from_cols_array_2d(&[x, y, z, [0.0, 0.0, 0.0, 1.0]]).transpose();
    let place = frame.carried.outer.unwrap_or(glam::Mat4::IDENTITY) * place;
    let raster_to_clip = cam * place * glam::Mat4::from_scale(glam::Vec3::splat(1.0 / s));
    let m = raster_to_clip.transpose().to_cols_array_2d();
    // Into the frame at the render scale, foreshortened so a particle's size
    // in the raster comes out at its size on screen.
    let k = s / r;
    let projection = [
        m[0].map(|v| v * s),
        m[1].map(|v| v * s),
        m[3].map(|v| v * k),
    ];
    let at = op.emitter_pos;
    let w_middle = m[3][0] * at[0] + m[3][1] * at[1] + m[3][2] * at[2] + m[3][3];
    let scale = place
        .x_axis
        .truncate()
        .cross(place.y_axis.truncate())
        .length()
        .sqrt();
    // A blurring layer draws each disc from where it was when the shutter
    // opened to where it was when it closed, as a streak is drawn.
    let blur = frame.carried.shutter > 0.0 && op.tail_seconds == 0.0 && op.mode != 1;
    let surface = frame.carried.surface.as_ref().map(|tris| {
        tris.iter()
            .map(|c| [c[0] * s, c[1] * s, c[2] * s, c[3]])
            .collect::<Vec<_>>()
    });
    let target = lumit_gpu::composite::scaled_size(cw, ch, r);
    let zoom = frame.camera.zoom.max(1.0);
    let lens = frame.camera.dof.map_or([0.0; 3], |dof| {
        let k = lumit_core::camera::coc_per_zoom(&dof, zoom) / 2.0 * super::dof::DOF_SOFTNESS;
        [k as f32 * r, zoom as f32, dof.focus_distance as f32]
    });
    let op = lumit_gpu::fx::particulate::ParticulateOp {
        projection: Some(projection),
        shape: if surface.is_some() { 10 } else { op.shape },
        path: surface.as_deref().unwrap_or(op.path),
        tail_seconds: if blur {
            frame.carried.shutter
        } else {
            op.tail_seconds
        },
        tail_lead: if blur {
            frame.carried.opens + frame.carried.shutter
        } else {
            0.0
        },
        ..*op
    };
    let middle = place.transform_point3(glam::Vec3::from(at) / s);
    let to_frame = [m[0].map(|v| v * r), m[1].map(|v| v * r), m[3]];
    let keep = Particulate::read(p).composite_on_original;
    let size = (src.width(), src.height());
    let picture = layer_plane(size, s).unwrap_or(to_frame);
    let joined = |colour: wgpu::Texture, depth: wgpu::Texture| {
        let plane = earlier().map_or(Some((picture, size)), |b| b.2);
        let drawn = (colour, depth, OwnLight::None);
        let (colour, depth, own) =
            crate::gpufx_phys::stacked(fx, ctx, src, (picture, keep, 0), drawn);
        join(depth, middle, plane, own);
        colour
    };
    if let Some(picture) = shapes(
        fx,
        ctx,
        src,
        raster,
        &op,
        &frame,
        place * glam::Mat4::from_scale(glam::Vec3::splat(1.0 / s)),
    ) {
        return Some(joined(picture.colour, picture.depth));
    }
    let (colour, depth) = fx.particulate_scene(
        ctx,
        src,
        raster,
        sprite,
        &op,
        &lumit_gpu::fx::particulate_scene::SceneView {
            target,
            k,
            soft: 1.0 / (zoom as f32 * r),
            occluder: frame.occluder.as_ref(),
            near: frame.near,
            fallback: if w_middle > 0.0 { 1.0 / w_middle } else { 0.0 },
            lens,
            scale,
            blur,
        },
    );
    Some(joined(colour, depth))
}

pub(crate) struct Physical {
    pub target: (u32, u32),
    pub to_frame: [[f32; 4]; 3],
    pub swept: Option<[[[f32; 4]; 3]; 2]>,
    pub camera: CameraPose,
    pub occluder: Option<wgpu::Texture>,
    pub near: f32,
    pub middle: glam::Vec3,
    pub from_comp: glam::Mat4,
    pub fallback: f32,
}

fn drawn_place(l: &lumit_gpu::composite::MbSample) -> glam::Mat4 {
    glam::Mat4::from_cols_array_2d(&lumit_gpu::composite::place_matrix(
        l.position,
        l.anchor,
        l.scale,
        l.rotation_deg,
        l.z,
        l.rotation_x_deg,
        l.rotation_y_deg,
    ))
}

fn own_place(l: &CompLayerDraw) -> glam::Mat4 {
    let place = lumit_gpu::composite::place_matrix(
        l.position,
        l.anchor,
        l.scale,
        l.rotation_deg,
        l.z,
        l.rotation_x_deg,
        l.rotation_y_deg,
    );
    let place = l
        .pre
        .map_or(place, |pre| lumit_gpu::composite::concat_place(pre, place));
    glam::Mat4::from_cols_array_2d(&place)
}

pub(crate) fn layer_plane((pw, ph): (u32, u32), s: f32) -> Option<[[f32; 4]; 3]> {
    let frame = FRAMES.with(|f| f.borrow().last().cloned())?;
    let place = frame.place?;
    let (s, r) = (s.max(1e-6), frame.render_scale.max(1e-6));
    let (qw, qh) = (pw as f32 / s, ph as f32 / s);
    let grown = glam::vec3(
        (frame.natural.0 - qw) * 0.5,
        (frame.natural.1 - qh) * 0.5,
        0.0,
    );
    let cam = crate::export::camera_mat(frame.comp.0, frame.comp.1, frame.camera);
    let m = cam
        * frame.carried.outer.unwrap_or(glam::Mat4::IDENTITY)
        * place
        * glam::Mat4::from_translation(grown)
        * glam::Mat4::from_scale(glam::vec3(1.0 / s, 1.0 / s, 1.0));
    let m = m.transpose().to_cols_array_2d();
    Some([m[0].map(|v| v * r), m[1].map(|v| v * r), m[3]])
}

pub(crate) fn physical(projection: [[f32; 4]; 3], s: f32, emitter: [f32; 3]) -> Option<Physical> {
    let [x, y, z] = projection;
    let frame = FRAMES.with(|f| f.borrow().last().cloned())?;
    let (cw, ch) = frame.comp;
    let r = frame.render_scale.max(1e-6);
    let s = s.max(1e-6);
    let x = [x[0], x[1], x[2], x[3] / s];
    let y = [y[0], y[1], y[2], y[3] / s];
    let z = [z[0] * s, z[1] * s, z[2] * s, z[3]];
    let cam = crate::export::camera_mat(cw, ch, frame.camera);
    let place = glam::Mat4::from_cols_array_2d(&[x, y, z, [0.0, 0.0, 0.0, 1.0]]).transpose();
    let outer = frame.carried.outer.unwrap_or(glam::Mat4::IDENTITY);
    let in_comp = place * glam::Mat4::from_scale(glam::Vec3::splat(1.0 / s));
    let raster = outer * in_comp;
    let m = (cam * raster).transpose().to_cols_array_2d();
    let swept = frame.carried.swept.map(|ends| {
        ends.map(|(pose, moved)| {
            let cam = crate::export::camera_mat(cw, ch, pose);
            let m = cam * outer * moved * outer.inverse() * raster;
            let m = m.transpose().to_cols_array_2d();
            [m[0].map(|v| v * r), m[1].map(|v| v * r), m[3]]
        })
    });
    let at = glam::Vec3::from(emitter);
    let w_middle = glam::Vec4::from(m[3]).dot(at.extend(1.0));
    Some(Physical {
        target: lumit_gpu::composite::scaled_size(cw, ch, r),
        to_frame: [m[0].map(|v| v * r), m[1].map(|v| v * r), m[3]],
        swept,
        camera: frame.camera,
        occluder: frame.occluder,
        near: frame.near,
        middle: raster.transform_point3(at),
        from_comp: in_comp.inverse(),
        fallback: if w_middle > 0.0 { 1.0 / w_middle } else { 0.0 },
    })
}

pub(crate) fn earlier() -> Option<(wgpu::Texture, glam::Vec3, Option<Plane>, OwnLight)> {
    PENDING.with(|p| {
        p.borrow()
            .as_ref()
            .map(|j| (j.depth.clone(), j.middle, j.plane, j.own.clone()))
    })
}

pub(crate) fn join(depth: wgpu::Texture, middle: glam::Vec3, plane: Option<Plane>, own: OwnLight) {
    PENDING.with(|p| {
        *p.borrow_mut() = Some(Joined {
            depth,
            middle,
            plane,
            own,
        })
    });
}

const MAX_SHAPES: usize = 20_000;

/// The particles of `op` each drawn as the model the frame carries, through
/// the mesh pass, lit by the layer's lights. `place` takes a particle in the
/// raster to comp pixels. `None` when there is no model, or no particle.
fn shapes(
    fx: &lumit_gpu::fx::FxEngine,
    ctx: &lumit_gpu::GpuContext,
    src: &wgpu::Texture,
    (w, h): (u32, u32),
    op: &lumit_gpu::fx::particulate::ParticulateOp<'_>,
    frame: &Frame,
    place: glam::Mat4,
) -> Option<ModelPicture> {
    use glam::{Mat4, Vec3};
    let (model, unit) = frame.carried.shape.as_ref()?;
    let (count, words) = fx.particulate_copies(ctx, src, (w, h), op, MAX_SHAPES as u32)?;
    // Positions first, then each one's size, turn, colour and id.
    let n = (op.cap as usize).min(MAX_SHAPES);
    let word = |i: usize| words.get(i).copied().unwrap_or(0);
    let float = |i: usize| f32::from_bits(word(i));
    let halves = |i: usize| {
        let v = word(i);
        [v & 0xffff, v >> 16].map(|b| lumit_gpu::fx::common::f16_to_f32(b as u16))
    };
    let copies: Vec<lumit_gpu::mesh::ModelCopy> = (0..(count as usize).min(n))
        .map(|i| {
            let at = Vec3::new(float(i * 3), float(i * 3 + 1), float(i * 3 + 2));
            let [r, g] = halves(5 * n + 2 * i);
            let [b, a] = halves(5 * n + 2 * i + 1);
            let id = word(7 * n + 2 * i).wrapping_mul(0x9e37_79b9);
            let spin = (id & 0xffff) as f32 / 65_536.0 * std::f32::consts::TAU;
            let up = (id >> 16) as f32 / 65_536.0 * 2.0 - 1.0;
            let round = (1.0 - up * up).max(0.0).sqrt();
            let axis = Vec3::new(round * spin.cos(), round * spin.sin(), up);
            // Shrunk as it fades, so it goes rather than pops.
            let size = float(3 * n + i) * a.clamp(0.0, 1.0);
            lumit_gpu::mesh::ModelCopy {
                place: (place
                    * Mat4::from_translation(at)
                    * Mat4::from_axis_angle(axis, float(4 * n + i))
                    * Mat4::from_scale(Vec3::splat(size)))
                .to_cols_array_2d(),
                tint: [r, g, b, a],
            }
        })
        .collect();
    if copies.is_empty() {
        return None;
    }
    let eye = frame.camera.position;
    let view = lumit_gpu::mesh::ModelView {
        comp: frame.comp,
        render_scale: frame.render_scale,
        samples: frame.samples,
        camera: crate::export::camera_mat(frame.comp.0, frame.comp.1, frame.camera),
        model_to_comp: *unit,
        poses: &[],
        shutter: &[],
        shutter_scenes: &[],
        lights: &frame.lights,
        material: lumit_gpu::fx::lighting::LightingMaterial {
            eye: [eye.0 as f32, eye.1 as f32, eye.2 as f32],
            ..frame.material
        },
        instances: &copies,
        casters: None,
        maps: None,
        display: crate::model::display(),
        environment: None,
        looks: &[],
        behind: None,
    };
    fx.model(ctx, model, &view).ok()
}

/// What `l`'s Particulate in the scene drew beside its picture: its depth,
/// and its emitter in comp pixels. Anything left over from a stack that is
/// not `l`'s goes.
pub(super) fn claim(l: &CompLayerDraw) -> Option<(Laid, glam::Vec3)> {
    let joined = PENDING.with(|p| p.borrow_mut().take())?;
    draws_in_scene(l).then_some(((joined.depth, joined.own), joined.middle))
}

/// While it is held, a Particulate in the scene draws into its frame.
pub(super) struct Seen;

impl Seen {
    pub(super) fn enter(frame: &Frame, l: &CompLayerDraw) -> Self {
        let frame = Frame {
            carried: l.in_scene.clone().unwrap_or_default(),
            natural: l.natural_size,
            place: Some(own_place(l)),
            lights: l.lights.clone(),
            material: l.material,
            ..frame.clone()
        };
        FRAMES.with(|f| f.borrow_mut().push(frame));
        Seen
    }
}

impl Drop for Seen {
    fn drop(&mut self) {
        FRAMES.with(|f| f.borrow_mut().pop());
    }
}

impl Realiser<'_> {
    /// How a Particulate in the scene among `layers` sees the frame, and the
    /// other 3D layers in its run made first, so the depth they lay is what
    /// the particles meet. The segment takes those pictures rather than
    /// making them again. Nothing for a segment without one.
    pub(super) fn scene_frame(
        &self,
        camera: Option<CameraPose>,
        (width, height): (u32, u32),
        layers: &[CompLayerDraw],
    ) -> (Option<Frame>, Vec<Option<Made>>) {
        let first = layers.iter().position(|l| draws_in_scene(l) && !plate(l));
        let needs_occluder = first.is_some();
        let Some(first) = first.or_else(|| layers.iter().position(draws_in_scene)) else {
            return (None, Vec::new());
        };
        let in_run = |l: &CompLayerDraw| l.three_d && !l.ends_run;
        let start = layers[..first]
            .iter()
            .rposition(|l| !in_run(l))
            .map_or(0, |i| i + 1);
        let end = layers[first..]
            .iter()
            .position(|l| !in_run(l))
            .map_or(layers.len(), |i| first + i);
        let pose = camera.unwrap_or_else(|| {
            lumit_core::camera::default_pose(f64::from(width), f64::from(height))
        });
        let cam = crate::export::camera_mat(width, height, pose);
        let own = &layers[first];
        let near = (cam * glam::vec4(own.position.0, own.position.1, own.z, 1.0)).w;
        let mut frame = Frame {
            comp: (width, height),
            render_scale: self.render_scale,
            camera: pose,
            occluder: None,
            near,
            carried: Carried::default(),
            natural: (0.0, 0.0),
            place: None,
            samples: self.samples,
            lights: Vec::new(),
            material: Default::default(),
        };
        if !needs_occluder {
            return (Some(frame), Vec::new());
        }
        let mut made: Vec<Option<Made>> = layers.iter().map(|_| None).collect();
        for (slot, l) in made.iter_mut().zip(layers).take(end).skip(start) {
            if super::shadow_only(l) || (draws_in_scene(l) && !plate(l)) {
                continue;
            }
            let entered = draws_in_scene(l).then(|| Seen::enter(&frame, l));
            let picture =
                self.layer_picture(l, camera, (width, height), (None, None, None), &mut None);
            let joined = entered.and_then(|_| PENDING.with(|p| p.take()));
            *slot = Some(Made { picture, joined });
        }
        frame.occluder = camera.map(|_| {
            let placed: Vec<_> = made
                .iter()
                .zip(layers)
                .filter_map(|(m, l)| {
                    m.as_ref()
                        .map(|m| super::placed_in_3d(&m.picture.0, l, m.picture.1))
                })
                .collect();
            let models: Vec<ModelPicture> = made
                .iter()
                .zip(layers)
                .filter_map(|(m, l)| {
                    let m = m.as_ref()?;
                    let (colour, _, depth) = &m.picture;
                    Some(ModelPicture {
                        colour: colour.clone(),
                        depth: m
                            .joined
                            .as_ref()
                            .map(|j| &j.depth)
                            .or(depth.as_ref())?
                            .clone(),
                        holdout: matches!(&l.source, DrawSource::Model(m) if m.holds_out()),
                        veil: false,
                    })
                })
                .collect();
            self.compositor.composite_depth_joined(
                &self.ctx,
                width,
                height,
                &[&placed],
                cam,
                1.0,
                near,
                self.render_scale,
                None,
                &models,
            )
        });
        (Some(frame), made)
    }

    pub(super) fn scene_lit(
        &self,
        l: &CompLayerDraw,
        tex: wgpu::Texture,
        (depth, own_light): &Laid,
        camera: Option<CameraPose>,
        (cw, ch): (u32, u32),
        casters: Option<&lumit_gpu::fx::lighting::ShadowCasters>,
    ) -> wgpu::Texture {
        // A model drawn as the particles was lit as it was drawn.
        let own = l.in_scene.as_ref();
        if l.lights.is_empty() || own.is_some_and(|c| c.shape.is_some()) || plate(l) {
            return tex;
        }
        if matches!(own_light, OwnLight::All) {
            return tex;
        }
        let pose = camera
            .unwrap_or_else(|| lumit_core::camera::default_pose(f64::from(cw), f64::from(ch)));
        let cam = crate::export::camera_mat(cw, ch, pose);
        let rows = cam.transpose().to_cols_array_2d();
        let a = glam::Mat3::from_cols_array_2d(&[
            [rows[0][0], rows[1][0], rows[3][0]],
            [rows[0][1], rows[1][1], rows[3][1]],
            [rows[0][2], rows[1][2], rows[3][2]],
        ]);
        let back = a.inverse();
        if !back.is_finite() {
            return tex;
        }
        let turn = -(back * glam::vec3(rows[0][3], rows[1][3], rows[3][3]));
        let per = cw as f32 / tex.width().max(1) as f32;
        let eye = pose.position;
        let op = lumit_gpu::fx::lighting::LightingOp {
            origin: turn.to_array(),
            du: (back.col(0) * per).to_array(),
            dv: (back.col(1) * per).to_array(),
            normal: back.col(2).to_array(),
            material: lumit_gpu::fx::lighting::LightingMaterial {
                eye: [eye.0 as f32, eye.1 as f32, eye.2 as f32],
                specular: 0.0,
                ..l.material
            },
            lights: l.lights.clone(),
            own_caster: None,
        };
        let scene = (depth, own_light.part());
        self.fx.lighting_scene(&self.ctx, &tex, scene, &op, casters)
    }
}
