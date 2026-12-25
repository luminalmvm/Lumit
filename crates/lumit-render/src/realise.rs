//! Turning a draw list into pixels on the graphics card.
//!
//! # In plain terms
//!
//! [`crate::draw`] describes a frame; this module *makes* it. [`Realiser`]
//! borrows the GPU primitives from whoever owns them — the egui Viewer, the
//! headless renderer the Flutter frontend drives, or the exporter — and walks a
//! draw list: upload each layer's pixels, convert them to the linear working
//! space, run its effect stack, apply its matte and masks, place it with its
//! transform, and blend it onto the accumulating frame. Nested comps recurse;
//! adjustment layers split the walk in two so the stack below can be
//! composited, processed, and blended back by coverage.
//!
//! Because every caller drives this one walk, a comp looks the same in the
//! viewport, in Flutter, and in the exported file.

use crate::draw::{AccumulationBelow, CompLayerDraw, DrawSource, LayerInputDraw};
use crate::graph_draw::{GraphDraw, GraphStep};
use grow::{grow_offset, grow_size};
use order::{draw_order, gas_under, runs_of};
use shadows::{casts_shadows, shadow_only};

pub(crate) mod below;
mod below_flow;
mod bounds;
mod frame;
mod graph;
mod grow;
mod inputs;
mod kept;
pub(crate) mod lighting;
mod looped;
mod mattes;
pub(crate) mod neighbour_textures;
mod order;
mod paint;
mod passes;
mod picture;
mod segment;
mod shadows;

pub(crate) mod dof;
pub(crate) mod scene;

/// One `node_graph` op's own walk, as [`crate::fxops::run_ops`] calls it: the
/// picture in, its raster, and the picture out. Borrowed for as long as the
/// draw the plan came from.
type GraphClosure<'a> = Box<dyn Fn(wgpu::Texture, u32, u32) -> wgpu::Texture + 'a>;

/// Where a node graph box's picture sits, in raster pixels from the frame's
/// top-left corner.
///
/// Never smaller than the frame, so a graph whose pictures all stay inside it
/// runs exactly as it did before a box kept anything past the edge. Past it, a
/// box keeps what a Read, a Transform or an undistort puts there, so the box
/// after it can bring it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bounds {
    x: i32,
    y: i32,
    w: u32,
    h: u32,
}

/// What a 3D viewport's ground is drawn with: a linear colour with straight
/// alpha, and where the floor is, in comp pixels: the x its lines are counted
/// from, its height, and how far apart its lines are. The picture a viewport
/// draws can be wider than the comp, so these come from the comp itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewGround {
    pub colour: [f32; 4],
    pub middle: f32,
    pub floor: f32,
    pub step: f32,
}

/// The GPU primitives that turn a comp draw list into a linear texture,
/// borrowed from whichever owner is compositing — a frontend's viewer, the
/// headless renderer, or the export renderer. Factoring the realise logic behind
/// one borrowed handle is what lets preview and export share a single re-render
/// path (`render_below_at`, docs/impl/temporal-rerender.md): all of them drive
/// the identical compositor, so a comp realises the same in the viewport and
/// the file.
pub struct Realiser<'a> {
    /// Owned handle (a cheap Arc-backed clone via [`lumit_gpu::GpuContext::
    /// from_parts`]) so the realise code can keep passing `&self.ctx`; the
    /// engines below cannot be cloned, so they stay borrowed.
    pub ctx: lumit_gpu::GpuContext,
    pub engine: &'a lumit_gpu::ColourEngine,
    pub compositor: &'a lumit_gpu::composite::Compositor,
    pub fx: &'a lumit_gpu::fx::FxEngine,
    pub lut_cache: &'a std::cell::RefCell<crate::fxops::LutCache>,
    /// The per-effect intermediate cache, held by the same owner as
    /// the LUT cache and for the same reason: it outlives a frame. Every
    /// layer's stack reads from it; only committed renders add to it (see
    /// [`crate::fxops::FxCache::keep_outputs`]).
    pub fx_cache: &'a std::cell::RefCell<crate::fxops::FxCache>,
    /// The preview render scale: every composite this
    /// walk performs allocates its target at [`lumit_gpu::composite::scaled_size`] of the
    /// comp dims while all geometry stays in logical comp pixels. A field
    /// rather than a parameter so the nested/below/adjustment recursions
    /// inherit it with no signature ripple. Export always builds with 1.0, so
    /// the preview == export identity is untouched at full scale.
    pub render_scale: f32,
    /// The project's anti-aliasing sample count (docs/impl/anti-aliasing.md):
    /// how many coverage samples per pixel the composite is drawn with. 1 is
    /// the picture Lumit made before the setting existed. A field beside
    /// [`Self::render_scale`], for the same reason — the nested, below and
    /// adjustment recursions inherit it with no signature ripple — but **not**
    /// like it in one way that matters: `render_scale` differs between preview
    /// and export by design, and this must not. Both paths read the same
    /// project field, which is what keeps the preview-equals-export identity
    /// true with anti-aliasing on.
    ///
    /// Already run through [`lumit_gpu::supported_sample_count`] by whoever
    /// built the realiser: by the time it is here it is a count this adapter
    /// really offers.
    pub samples: u32,
    /// The frame's recorder, when this render is being watched (docs/13 §7.1):
    /// it counts finished layers for the Viewer's progress bar and measures
    /// each layer and effect for the render-time indicators. `None` — every
    /// frame of playback, and every unwatched render — walks exactly as it did
    /// before this existed: no clocks, no fences, no extra allocations.
    pub profiler: Option<&'a crate::profile::FrameProfiler>,
    /// The footage input transforms this frame may need, already baked and
    /// uploaded (docs/impl/ocio.md §5.2). `None` — no config, an unusable
    /// one, or any of the test builders — means every source linearises
    /// through the built-in interpretation, which is what this always did.
    ///
    /// Every source of **image content** reads through it: a layer's own pixels
    /// ([`DrawSource::Pixels`]), a matte source's ([`crate::draw::MatteDraw`]),
    /// and a layer input's — a Light wrap background plate, a Texturize texture
    /// ([`crate::draw::DofInputDraw`]). A mask's coverage raster is not image
    /// content: it is a shape's alpha, drawn by Lumit rather than decoded from
    /// anybody's camera, so it has no colour space to be interpreted through and
    /// takes the built-in path deliberately.
    pub colour_inputs: Option<&'a crate::colour::InputTransforms>,
    /// The project's OCIO config, loaded and usable, for the OCIO effects'
    /// tables (docs/08 §3.97). `None` - no config, an unusable one, or any of
    /// the test builders - leaves the three config-bound OCIO effects as
    /// passthroughs; the file transform reads its file either way.
    pub colour_config: Option<&'a std::sync::Arc<crate::colour::Loaded>>,
    /// The flow backend a composite measurement runs on (docs/08 §3.2),
    /// held by the render's owner beside the caches above and for the same
    /// reason: the solver's plan is worth keeping between frames. `None` — a
    /// caller that never asks for one, and every builder in the tests that has
    /// no use for it — means a Motion blur or Datamosh on an adjustment or
    /// Precomp layer degrades to the passthrough it was before this existed,
    /// which is exactly what an unavailable GPU flow does too.
    pub flow: Option<&'a std::cell::RefCell<CompositeFlow>>,
    /// Makes Clone to points' pictures for a stream that was only made
    /// during the render, handed where the list belongs and how many points
    /// the stream holds ([`crate::build::late_clone_pictures`]). The render's
    /// owner supplies it, since it holds the document and the decoded pixels
    /// and this walk holds neither. `None`, which is every builder in the
    /// tests, leaves such a list absent, so nothing is stamped.
    pub late_clones: Option<&'a LateCloneMaker<'a>>,
    /// Where the walk tells the Viewer how far a node graph composition's
    /// picture reaches past its frame. Each graph walked on its own sets it
    /// as its Output is cut back to the frame, so the outermost graph, which
    /// finishes last, is the one left in it. `None` for every render that
    /// draws no outline.
    pub graph_reach: Option<&'a std::cell::Cell<Option<Reach>>>,
}

/// How far a node graph composition's picture reaches past its frame:
/// `[left, top, right, bottom]` in the composition's own pixels from the
/// frame's top-left corner, and whether it got as far as a box may keep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    pub rect: [f32; 4],
    pub at_limit: bool,
}

pub type LateCloneMaker<'a> = dyn Fn(&crate::draw::LateClones, usize) -> Vec<LayerInputDraw> + 'a;

/// The flow backend for measuring a **composite's** motion (docs/08 §3.2),
/// built on the render's own device the first time a layer actually asks for
/// one.
///
/// # In plain terms
///
/// Measuring motion means comparing two pictures, and building the flow solver
/// compiles a dozen shaders. A project with no Motion blur and no Datamosh
/// on an adjustment or Precomp layer never asks, so it never pays: this starts
/// empty and fills itself in on the first question.
#[derive(Default)]
pub struct CompositeFlow {
    engine: Option<lumit_flow::FlowEngine>,
    neighbours: neighbour_textures::NeighbourTextures,
    /// The synthesis model a Precomp on Flow with RIFE paints with, opened
    /// as the decode pool opens its own.
    synthesis: Option<(
        u64,
        Result<lumit_ml::synthesis::Synthesis, lumit_ml::error::MlError>,
    )>,
    /// Whether a model that will not paint fails the frame, as an export's
    /// does, and the sentence it failed with.
    refuse: bool,
    refused: Option<String>,
}

impl Realiser<'_> {
    /// As [`Self::realise`], but compositing only `region` of the composition
    /// — the Viewer's region of interest. The returned texture is the
    /// region's size, not the comp's, and every layer lands where it would
    /// have, simply windowed.
    ///
    /// **A region is refused, and the whole frame composited, when the draw
    /// list holds an adjustment layer or a motion-blurring layer.** Both stage
    /// through a comp-sized intermediate whose maths is written against the
    /// comp raster, and a half-applied window there would be a wrong picture
    /// rather than a slow one. The caller crops the result instead, so what it
    /// gets back is the same picture either way — a region never changes the
    /// image, only how much of it is computed. `realise` itself is the
    /// no-region entry, which is also what the nested-comp recursion below
    /// calls: a Precomp renders itself entire, and this comp's window applies
    /// once, to the finished thing.
    ///
    /// `ground` is a 3D viewport's ground: the floor is drawn into the picture
    /// wherever no 3D layer is nearer. Only ever given for the comp a viewport
    /// shows, never for a Precomp inside it.
    #[allow(clippy::too_many_arguments)]
    pub fn realise_region(
        &self,
        camera: Option<lumit_core::model::CameraPose>,
        width: u32,
        height: u32,
        background: [f64; 4],
        layers: &[CompLayerDraw],
        region: Option<lumit_gpu::composite::Region>,
        ground: Option<ViewGround>,
    ) -> wgpu::Texture {
        if let Some(fitted) = self.within_limit(width, height) {
            return fitted
                .realise_region(camera, width, height, background, layers, region, ground);
        }
        let region = region.filter(|_| region_is_safe(layers));
        // Depth is what tells the profiler which layers are rows of the
        // composition being rendered and which are inside a Precomp (see
        // crate::profile). Paired around the whole walk, recursion included, so
        // a nested comp's layers can never be mistaken for this comp's.
        if let Some(p) = self.profiler {
            p.enter_comp();
        }
        // One command buffer for the whole walk, recursion included. Every pass
        // below records into it and nothing reaches the driver until the
        // outermost `end_frame`, so a frame costs one round trip rather than one
        // per layer and per effect. `begin_frame` nests, which is what lets this
        // sit on the recursive entry point rather than being threaded by hand.
        //
        // It is also the one place a frame's video memory can still be refused
        // (docs/13 §3): a texture cannot be denied half way through a pass, so
        // the whole frame is reserved for before a single one of them records.
        let (tw, th) = lumit_gpu::composite::scaled_size(width, height, self.render_scale);
        // A frame that can never fit is not drawn: the caller hears of it
        // from the context and shows nothing of this.
        let out = if self.open_frame(tw, th, layers) {
            self.realise_at_depth(camera, width, height, background, layers, region, ground)
        } else {
            self.transparent(1, 1)
        };
        self.ctx.end_frame();
        if !self.ctx.inside_frame() {
            self.compositor.drop_unreserved();
            self.fx_cache.borrow_mut().close_nested();
        }
        if let Some(p) = self.profiler {
            p.leave_comp();
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn realise_at_depth(
        &self,
        camera: Option<lumit_core::model::CameraPose>,
        width: u32,
        height: u32,
        background: [f64; 4],
        layers: &[CompLayerDraw],
        region: Option<lumit_gpu::composite::Region>,
        mut ground: Option<ViewGround>,
    ) -> wgpu::Texture {
        // The actual raster this comp's composites land on; all geometry
        // below stays in the logical `width`×`height` comp pixels.
        let (tw, th) = lumit_gpu::composite::scaled_size(width, height, self.render_scale);
        let (surround, layers) = crate::environment::peel(layers);
        // Only the look a comp exports with takes it, the others being for
        // seeing the models themselves.
        let surround = surround.filter(|_| crate::model::display().takes_shadows());
        let lit_by = surround.map(|d| (d, self.environment_light(d)));
        let mut acc = lit_by
            .as_ref()
            .filter(|(d, _)| d.background)
            .and_then(|(d, e)| self.environment_background(e, d, camera, (width, height)));
        let environment = lit_by.as_ref().map(|(_, e)| e);
        let on_ground = acc.is_none();
        let mut start = 0usize;
        // The depth of the layers below, made only when an adjustment layer's
        // effect reads it, as metres per unit of the camera's view.
        let metres_per_w = camera.and_then(|pose| {
            let ppm = layers
                .iter()
                .find_map(|l| below::px_per_metre(&l.dof_inputs))?;
            Some((pose.zoom / ppm.max(1e-6)) as f32)
        });
        let mut depth: Option<wgpu::Texture> = None;
        let mut acc_key = (acc.is_none()
            && region.is_none()
            && environment.is_none()
            && metres_per_w.is_none()
            && self.keeps_composites())
        .then_some(kept::CLEARED);
        for (i, l) in layers.iter().enumerate() {
            // The haze ends its segment, and so does the picture glass bends.
            let haze = matches!(l.source, DrawSource::Haze(_));
            let glass = crate::model_layer::glass_starts(layers, i);
            if !haze && !glass && !matches!(l.source, DrawSource::Adjust) {
                continue;
            }
            let mut particles = None;
            let mut below_key = (!haze && !glass)
                .then(|| {
                    let at = (width, height);
                    self.segment_key(acc_key, camera, at, background, &layers[start..i])
                })
                .flatten();
            let below = self.kept_segment(&mut below_key, !l.flow_below.is_empty(), || {
                self.realise_segment(
                    camera,
                    width,
                    height,
                    background,
                    &layers[start..i + usize::from(haze)],
                    &acc,
                    region,
                    None,
                    None,
                    metres_per_w.map(|metres_per_w| below::Scene {
                        metres_per_w,
                        depth: &mut depth,
                        particles: &mut particles,
                        exclude: below::exclude(l),
                    }),
                    if haze { ground.take() } else { None },
                    environment,
                )
            });
            acc_key = self.adjusted_key(Self::adjust_input(below_key, l), l);
            if haze || glass {
                (acc, start) = (Some(below), i + usize::from(haze));
                let at = (width, height);
                self.lay_behind(layers, i, &acc, camera, at, background, region, environment);
                continue;
            }
            // An adjustment layer processes the composite below, which has no
            // footage neighbour frames. A temporal effect's neighbours are
            // the below-stack built again (`measure_below_flow`). Its LUT and
            // depth-of-field effects still apply (§3.11, §3.22): load/render
            // them the same way the per-layer path does, so preview stays
            // identical to export. The adjustment stack runs on the
            // comp-sized composite, so its depth inputs resample to comp size.
            let tables = self.load_tables(&l.colour_tables);
            let layer_inputs = self.render_op_inputs(
                &l.fx,
                &l.dof_inputs,
                (tw, th),
                l.natural_size,
                depth.as_ref(),
            );
            let mattes = self.render_layer_inputs(&l.mattes, tw, th, l.natural_size, None);
            let flare_lens = self.load_flare_lens(&l.flare_lens_files);
            // The stack was resolved against the comp raster; this render
            // target may be smaller (reduced-resolution preview), and every
            // px-dimensioned parameter must shrink with it or the flare's
            // light (and every aperture and radius) lands past where the
            // user put it.
            let fx_ops = match l.fx_ref_width {
                Some(ref_w) if ref_w > 0.0 => {
                    let mut ops = l.fx.clone();
                    ops.rescale_spatial(tw as f32 / ref_w);
                    ops
                }
                _ => l.fx.clone(),
            };
            // Posterize Time everything-below (docs/08 §3.25): the input this
            // adjustment's own effects run on is the below-stack held at the
            // posterised time, not the plain below-composite. The held draws and
            // camera were built by the shared `below_draws_at` (identical to the
            // texture export's `render_below_at` produces); the coverage
            // blend below still lays the result over the live below-at-t, so a
            // mask reveals the held region. None on an ordinary adjustment.
            // Accumulation motion blur (docs/08 §3.26) takes precedence: it
            // renders N sub-frame below-stacks and averages them; else Posterize
            // holds one below-stack; else the plain below-composite.
            // An adjustment layer's own cost starts here: everything below it
            // has been composited (and timed as its own layers), and what
            // follows — the held or accumulated below-stack, this stack, the
            // coverage and the blend — is what this row is spending.
            let (started, mut fx_ms) = self.layer_clock();
            let fx_input = if let Some(ab) = &l.accumulation_below {
                self.accumulate_below(width, height, background, ab, &below)
            } else if let Some(tb) = &l.temporal_below {
                self.realise_moment(tb.camera, (width, height), background, &tb.draws)
            } else {
                below.clone()
            };
            // **The motion of the composite below** (docs/08 §3.2). An
            // adjustment layer has no decoded frames, so its Motion blur
            // and Datamosh used to bind nothing and pass through — on exactly
            // the layer §3.2 calls the commonest place to put the effect. The
            // below-stack was built again at each neighbour time; realise it
            // and measure between the two here, where both are textures.
            // Empty unless one of those effects is live.
            let one_by_one = neighbour_textures::one_at_a_time(l);
            let own = fx_input.clone();
            let rebuild = |offset: i32| match offset {
                0 => Some(own.clone()),
                _ => self.rebuilt_neighbour(l, offset, (width, height), background),
            };
            let (mut flow_neighbours, flow) = if one_by_one {
                (Vec::new(), Vec::new())
            } else {
                self.measure_below_flow(l, &fx_input, width, height, background)
            };
            if !one_by_one && neighbour_textures::shows_cells(l) {
                flow_neighbours.push((0, own.clone()));
            }
            // A Node graph effect on an adjustment layer applies to the
            // composite below, which is the picture it is handed - so the
            // closures are built here exactly as they are for a layer's own
            // stack.
            let plans = self.graph_closures(l, tw);
            let graphs: Vec<&dyn Fn(wgpu::Texture, u32, u32) -> wgpu::Texture> =
                plans.iter().map(|f| &**f).collect();
            // The adjustment's own stack, coverage and blend all run on the
            // ACTUAL raster: `adjust_blend` reads its three inputs texel by
            // texel, so they must agree on their size.
            let processed = crate::fxops::run_ops(
                self.fx,
                &self.ctx,
                fx_input,
                tw,
                th,
                &fx_ops,
                &flow_neighbours,
                &flow,
                &tables,
                &layer_inputs,
                &flare_lens,
                &mattes,
                &l.mask_paths,
                &l.points_schedules,
                // An adjustment layer has no source frames, so nothing was
                // ever propagated through it: a Roto brush there passes
                // through. It can still stamp clones over a late stream.
                &crate::fxops::Side {
                    late: Some(&|slot: usize, points: usize| {
                        self.late_clones(l.dof_inputs.get(slot), points, tw, th, l.natural_size)
                    }),
                    neighbour: one_by_one.then_some(neighbour_textures::fetching(l, &rebuild)),
                    most: Some([0, 0]),
                    ..crate::fxops::Side::NONE
                },
                &graphs,
                fx_ms.as_mut(),
                Self::adjust_input(below_key, l).map(|key| (self.fx_cache, key)),
            );
            // An adjustment layer's stack cannot grow the raster: what
            // follows blends it against the composite beneath it, texel for
            // texel, and there is no "beneath" outside the comp to grow into.
            // A Tile above 100 % output on an adjustment layer therefore reads
            // as the plain clipped tiling it always did.
            let processed = lumit_gpu::fx::fit_centred(&self.ctx, processed, tw, th);
            let processed = if l.blend == lumit_gpu::composite::Blend::Normal {
                processed
            } else {
                self.overlay(
                    &below,
                    &processed,
                    l.blend,
                    l.display_blend,
                    (width, height),
                )
            };
            let everywhere = mattes::adjusts_everything(l, (width, height));
            let covered = background == [0.0; 4]
                || (on_ground && mattes::stays_solid(l, &layers[..i], background));
            let adjusted = if everywhere && covered {
                processed
            } else {
                let coverage = if everywhere {
                    self.engine.upload_srgb8(&self.ctx, &[255; 4], 1, 1)
                } else {
                    self.coverage_texture(camera, width, height, l)
                };
                self.fx.adjust_blend(
                    &self.ctx,
                    &below,
                    &processed,
                    &coverage,
                    tw,
                    th,
                    (l.opacity / 100.0).clamp(0.0, 1.0),
                    background,
                )
            };
            acc = Some(match particles {
                Some(ref colour) => self.overlay(
                    &adjusted,
                    colour,
                    lumit_gpu::composite::Blend::Normal,
                    l.display_blend,
                    (width, height),
                ),
                None => adjusted,
            });
            self.layer_done(l, started, fx_ms);
            // Handed to the card now, and the card kept close behind. Recorded
            // as one batch, every adjustment layer's pictures stay alive until
            // the frame is submitted, so a stack of them outgrows the card
            // long before the governor's count says it is full.
            self.ctx.flush_paced();
            start = i + 1;
        }
        self.realise_segment(
            camera,
            width,
            height,
            background,
            &layers[start..],
            &acc,
            region,
            None,
            None,
            None,
            ground,
            environment,
        )
    }
}

/// A 3D layer's picture where it really sits, motion blur or not: the plane
/// its rays meet and its place in the depth order.
pub(crate) fn placed_in_3d<'a>(
    texture: &'a wgpu::Texture,
    l: &CompLayerDraw,
    g: (f32, f32),
) -> lumit_gpu::composite::CompositeLayer<'a> {
    let (dx, dy) = grow_offset(l.natural_size, g);
    lumit_gpu::composite::CompositeLayer {
        texture,
        size: grow_size(l.natural_size, g),
        position: l.position,
        anchor: (l.anchor.0 + dx, l.anchor.1 + dy),
        scale: l.scale,
        rotation_deg: l.rotation_deg,
        opacity: l.opacity,
        z: l.z,
        rotation_x_deg: l.rotation_x_deg,
        rotation_y_deg: l.rotation_y_deg,
        three_d: true,
        matte: None,
        blend: l.blend,
        layer_mask: None,
        pre: l.pre,
        premultiplied: l.picture_premultiplied(false),
    }
}

/// Whether this layer's picture goes straight from its upload to the composite
/// draw, with nothing in between that wants the linear working format.
///
/// **In plain terms.** The composite samples a layer through a sampler, so an
/// eight-bit sRGB texture reads as the same linear values the linearise pass
/// would have written into a working-format copy of it. Everything else that
/// touches a layer's picture wants the working format: an effect stack, the
/// lighting pass, the camera's depth of field, and the motion-blur average,
/// whose fp32 accumulation is what keeps a still layer bit-exact (docs/06 §4).
/// One of those and the layer linearises as it always did.
fn straight_to_composite(l: &CompLayerDraw, camera: Option<lumit_core::model::CameraPose>) -> bool {
    l.fx.is_empty()
        && l.lights.is_empty()
        && l.mb.is_empty()
        && !(l.three_d && camera.is_some_and(|c| c.dof.is_some()))
        && l.material.casts_shadows == lumit_gpu::fx::lighting::LightingShadows::Off
}

/// Whether a region of interest can be applied to this draw list, or
/// whether the whole frame has to be composited and cropped instead.
///
/// Two stagings are written against a comp-sized intermediate: an **adjustment
/// layer**, whose effect stack runs on the composite of everything below it,
/// and a **motion-blurring layer**, whose sub-frame copies are averaged into a
/// comp-sized texture first. Windowing either of them halfway would produce a
/// wrong picture rather than a fast one, so the region steps aside and the
/// caller crops. Nothing about the image changes — only how much of it was
/// computed to get there.
fn region_is_safe(layers: &[CompLayerDraw]) -> bool {
    !layers.iter().any(CompLayerDraw::needs_whole_frame)
}

fn upload_roto_matte(ctx: &lumit_gpu::GpuContext, m: &crate::draw::RotoMatteDraw) -> wgpu::Texture {
    let mut table = [0u16; 256];
    for (v, bits) in table.iter_mut().enumerate() {
        *bits = lumit_gpu::fx::common::f16_bits(v as f32 / 255.0);
    }
    let n = (m.width as usize) * (m.height as usize);
    let mut halfs = Vec::with_capacity(n * 4);
    for i in 0..n {
        let a = table[usize::from(m.gray.get(i).copied().unwrap_or(0))];
        halfs.extend_from_slice(&[a, a, a, a]);
    }
    lumit_gpu::fx::common::upload_linear_f16(ctx, &halfs, m.width, m.height)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests;
