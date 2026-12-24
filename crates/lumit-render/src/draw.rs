//! The draw list: what one composited comp frame is made of, as plain data.
//!
//! # In plain terms
//!
//! Between "here is the document" and "here are the finished pixels" sits one
//! honest, inspectable middle step: a **draw list**. Each entry
//! ([`CompLayerDraw`]) says *this picture, at this size, placed here, at this
//! opacity, through this blend mode, with these effects already resolved to
//! plain numbers*. Nothing in this file touches the graphics card, opens a file,
//! or knows which frontend is asking — it is a description, not an action.
//!
//! That separation is the whole point. [`crate::build`] turns a document into a
//! draw list (cheap, CPU-only, no decoding), and [`crate::realise`] turns a draw
//! list into a texture (the expensive GPU part). Because building is cheap and
//! reuses already-decoded pixels, dragging an effect value re-runs only the
//! build and the composite — the video frames underneath are never decoded
//! again. That is what makes a value drag feel instant.

impl MatteDraw {
    pub(crate) fn chain(
        comp: &lumit_core::model::Composition,
        layer: &lumit_core::model::Layer,
        mut draw: impl FnMut(lumit_core::model::MatteRef, &lumit_core::model::Layer) -> Option<Self>,
    ) -> Option<Self> {
        let mut chain = lumit_eval::matte::sources(comp, layer)
            .take_while(|_| !crate::cancel::requested())
            .map_while(|(link, src)| draw(link, src));
        let mut first = chain.next()?;
        first.sources.extend(chain);
        Some(first)
    }
}

/// What a stack's effects are handed besides the picture, each list 1:1 with
/// the effects in it that take one.
#[derive(Default)]
pub(crate) struct Extras {
    pub colour_tables: Vec<Option<crate::colour::TableRequest>>,
    pub dof_inputs: Vec<LayerInputDraw>,
    pub mattes: Vec<LayerInputDraw>,
    pub mask_paths: Vec<lumit_core::mask::MaskPolyline>,
    pub roto_mattes: Vec<Option<RotoMatteDraw>>,
    pub planes: Vec<Option<PlaneDraw>>,
    pub points_schedules: Vec<lumit_core::fx::points::schedule::PointsSchedule>,
    pub flare_lens_files: Vec<Option<lumit_core::fx::lens::LensSource>>,
    pub graph_fx: Vec<GraphDraw>,
}

pub struct MatteDraw {
    pub(crate) sources: Vec<MatteDraw>,
    pub rgba: Bytes,
    pub tex_w: u32,
    pub tex_h: u32,
    pub format: lumit_media::decode::PixelFormat,
    pub natural_size: (f32, f32),
    pub position: (f32, f32),
    pub anchor: (f32, f32),
    pub scale: (f32, f32),
    pub rotation_deg: f32,
    pub opacity: f32,
    pub z: f32,
    pub rotation_x_deg: f32,
    pub rotation_y_deg: f32,
    pub three_d: bool,
    /// The matte source's parents, as [`CompLayerDraw::pre`] carries a
    /// layer's, so a parented matte moves with them.
    pub pre: Option<[[f32; 4]; 4]>,
    pub luma: bool,
    pub inverted: bool,
    /// The stack the matte source's own picture runs, styles included, at its
    /// layer time (docs/impl/layer-input.md). Non-empty only when the consumer's
    /// `MatteRef::source` is `EffectsAndMasks` — the effects then run on the matte
    /// texture (upload → linearise → `run_ops`) before it is composited alone, so
    /// a keyed or blurred matte gates by its processed pixels. Empty for None /
    /// Masks (the raw pixels carried in `rgba`, with or without masks baked in).
    /// The source's frames at other moments are not fed through, so an Echo or
    /// a Motion blur on it shows a still (documented boundary).
    pub fx: lumit_core::fx::params::ResolvedStack,
    /// What the effects in `fx` are handed besides the picture, as the layer's
    /// own draw carries it.
    pub(crate) own: Extras,
    /// Set when the matte source is a **Precomp**: the nested comp's
    /// own draw list, realised recursively exactly as a Precomp layer's
    /// picture is — `rgba` is then empty and `tex_w`/`tex_h` are the nested
    /// comp's size. A comp has no pixels until it is rendered, so `pixels_for`
    /// answers None for one, and a track matte set to a precomp silently
    /// gated nothing at all until this field existed (the layer-input twin of
    /// the same hole was `DofInputDraw::nested`). Masks cuts it to the Precomp
    /// layer's own masks, and Effects and masks runs that layer's own stack on
    /// it too.
    pub nested: Option<Box<NestedInputDraw>>,
    /// The matte source's own OCIO colour space, carried for the same
    /// reason and read the same way as [`DrawSource::Pixels::colour_space`]: a
    /// matte drawn from footage is image content, and log footage read as
    /// though it were sRGB gates by the wrong shape. `None` — a source that is
    /// not footage, one nobody has assigned, and a Precomp matte, whose layers
    /// were each interpreted as themselves when the nested comp was realised.
    pub colour_space: Option<String>,
}

/// One Roto brush's matte for one frame, as the draw carries it: the
/// propagation's gray8 plane at the source raster, shared rather than copied
/// (the store hands out an `Arc` and this is that same allocation).
#[derive(Clone)]
pub struct RotoMatteDraw {
    pub width: u32,
    pub height: u32,
    pub gray: std::sync::Arc<Vec<u8>>,
    pub place: Option<crate::placement::BakedPlace>,
}

/// One planes-tier effect's plane for one frame, as the draw carries it
/// (docs/impl/addons.md §6.1): the analysis's bytes at the **model's** own
/// raster, shared rather than copied (the store hands out an `Arc` and this is
/// that same allocation).
#[derive(Clone)]
pub struct PlaneDraw {
    /// The effect instance the plane belongs to, and the source frame it was
    /// made for. Not read by the draw itself: it is what the realiser
    /// remembers an uploaded texture under, so a plane that has not changed is
    /// not re-uploaded on every repaint.
    pub instance: uuid::Uuid,
    pub source_frame: i64,
    /// The name of the run these bytes came out of
    /// ([`crate::planes::content`]). Part of the memo's own name, because a
    /// second analysis of the same instance and frame is genuinely different
    /// bytes and the memo would otherwise hand back the first one's texture.
    pub content: u64,
    pub width: u32,
    pub height: u32,
    pub kind: crate::planes::PlaneKind,
    pub data: std::sync::Arc<Vec<u8>>,
    pub place: Option<crate::placement::BakedPlace>,
}

/// A depth-of-field depth input packaged for the compositor (docs/impl/
/// layer-input.md §2): the referenced layer's **source** pixels, ready for
/// [`crate::fxops::layer_input::render_layer_input`] to resample into the consuming layer's
/// working raster. The referenced layer is rendered source-only (its own
/// effect stack is not applied), exactly as a matte source is — so a depth
/// reference can never recurse into another effect, and the preview and export
/// threads produce the same depth pass.
pub struct DofInputDraw {
    pub rgba: Bytes,
    pub tex_w: u32,
    pub tex_h: u32,
    /// How wide `rgba`'s samples are — a depth pass arrives as an OpenEXR
    /// more often than not, and that is exactly the input this carries.
    pub format: lumit_media::decode::PixelFormat,
    /// The depth layer's own effect stack, resolved at its layer time — run on
    /// the depth texture before it is resampled, when the consuming effect's
    /// depth source is `EffectsAndMasks` (mirroring the matte). Empty for
    /// None / Masks (the raw pixels are carried in `rgba`). Temporal inputs are
    /// not fed through an effects-and-masks depth input in v1 (matte boundary).
    pub fx: lumit_core::fx::params::ResolvedStack,
    /// The depth layer's `lut` file paths, 1:1 with the `lut` ops in
    /// `fx`. Empty unless the depth source is `EffectsAndMasks` and the depth
    /// layer has a LUT.
    pub colour_tables: Vec<Option<crate::colour::TableRequest>>,
    /// Its lens texts and Sprite flare designs, 1:1 with the lens ops in `fx`
    /// as a layer's own [`CompLayerDraw::flare_lens_files`] are.
    pub flare_lens_files: Vec<Option<lumit_core::fx::lens::LensSource>>,
    /// The referenced layer's own baked pictures, 1:1 with the matching ops in
    /// `fx` exactly as a layer's own are. Non-empty only when the consumer
    /// reads it through Effects and masks and the layer wears such an effect.
    ///
    /// Here because a referenced layer's stack used to run with every side
    /// carriage empty, so a Roto brush or a Depth on the layer somebody pointed
    /// a Matte row at rendered as a passthrough and the consumer read the plain
    /// footage (docs/impl/addons.md §13).
    pub roto_mattes: Vec<Option<RotoMatteDraw>>,
    pub planes: Vec<Option<PlaneDraw>>,
    /// Set when the referenced layer is a **Precomp**: the nested
    /// comp's own draw list, realised recursively exactly as a Precomp
    /// layer's picture is — `rgba` is then empty and `tex_w`/`tex_h` are the
    /// nested comp's size. `pixels_for` has no pixels for a comp (they only
    /// exist on the GPU), which is why "a white circle in a precomp" as a
    /// flare matte silently detected nothing until this field existed. The
    /// source-mode masks/effects toggles say whether the Precomp layer's own
    /// masks and stack run on it, as they do for a [`MatteDraw`].
    pub nested: Option<Box<NestedInputDraw>>,
    /// The referenced layer's own OCIO colour space, as
    /// [`MatteDraw::colour_space`] carries a matte's: a Light wrap background
    /// plate or a Texturize texture is a picture, and it is interpreted through
    /// the space its footage item was tagged with rather than the built-in
    /// assumption. `None` for anything that is not tagged footage.
    pub colour_space: Option<String>,
    /// The referenced layer's own width and height, px at composition size.
    /// The picture is stretched over the consuming layer's raster on its way
    /// in, so this is the only place its shape survives.
    pub natural: [f32; 2],
    /// Where the picture sits on the consuming layer, from the effect's Map
    /// placement row. `None` stretches it over the consuming layer's raster,
    /// as every read did before the row existed.
    pub place: Option<Box<MapPlace>>,
    /// The plans of the referenced layer's own Node graph effects, 1:1 with
    /// the `node_graph` ops in `fx` exactly as [`CompLayerDraw::graph_fx`] is
    /// with a layer's own. Empty unless its stack is folded in and applies a
    /// graph.
    pub graph_fx: Vec<GraphDraw>,
    /// The birth schedules of the referenced layer's own points effects, 1:1
    /// with them as [`CompLayerDraw::points_schedules`] is with a layer's own,
    /// so a Particulate in a stack drawn at another moment, or for another
    /// layer, draws its particles. Empty unless its stack is folded in.
    pub points_schedules: Vec<lumit_core::fx::points::schedule::PointsSchedule>,
    pub mask_paths: Vec<lumit_core::mask::MaskPolyline>,
}

impl DofInputDraw {
    pub(crate) fn plain_name(&self) -> Option<u128> {
        let plain = self.fx.is_empty() && self.nested.is_none();
        self.rgba.raster_name().filter(|_| plain)
    }

    pub(crate) fn past_edges(
        &self,
        texels: [u32; 2],
    ) -> ([f32; 2], Option<std::borrow::Cow<'_, MapPlace>>) {
        let place = self.place.as_deref();
        if texels == [0, 0] {
            return (self.natural, place.map(std::borrow::Cow::Borrowed));
        }
        let per = self.natural[0] / self.tex_w.max(1) as f32;
        let [x, y] = texels.map(|n| n as f32 * per);
        let moved = lumit_gpu::composite::place_matrix(
            (-x, -y),
            (0.0, 0.0),
            (100.0, 100.0),
            0.0,
            0.0,
            0.0,
            0.0,
        );
        let onto = |to| lumit_gpu::composite::concat_place(to, moved);
        (
            [self.natural[0] + x * 2.0, self.natural[1] + y * 2.0],
            place.map(|p| {
                std::borrow::Cow::Owned(MapPlace {
                    placed: p.placed.map(onto),
                    ..*p
                })
            }),
        )
    }

    pub(crate) fn lies_like(&self, other: &Self) -> bool {
        let lie = |d: &Self| (d.tex_w, d.tex_h, d.format, d.natural);
        lie(self) == lie(other)
            && self.colour_space == other.colour_space
            && self.place == other.place
    }
}

/// A layer picture read as a map, set down on the consuming layer rather than
/// stretched over it.
#[derive(Clone, PartialEq)]
pub struct MapPlace {
    /// The referenced layer's own pixels to the consuming layer's, both px at
    /// comp size, as the two sit in the composition. `None` centres the
    /// picture at its own size.
    pub placed: Option<[[f32; 4]; 4]>,
    /// What the map reads where the layer's picture is not.
    pub ground: [f64; 4],
    pub part: bool,
}

impl LayerInputDraw {
    /// The referenced layer's own size, px at composition size. `None` where
    /// there is no other layer: an unset row, or the effect's own input.
    #[must_use]
    pub fn size(&self) -> Option<[f32; 2]> {
        match self {
            // Set down where it sits in the comp, the picture is the consuming
            // layer's own.
            LayerInputDraw::Layer(d) if d.place.as_ref().is_some_and(|p| p.placed.is_some()) => {
                None
            }
            LayerInputDraw::Layer(d) => Some(d.natural),
            _ => None,
        }
    }
}

/// What a layer-input parameter resolves to for one effect op (docs/impl/
/// layer-input.md): nothing, this effect's own input, or another
/// layer's picture. One of these per op that declares a Layer parameter,
/// 1:1 and in order with those ops.
// A handful of these a frame, so the picture is kept inline.
#[allow(clippy::large_enum_variant)]
pub enum LayerInputDraw {
    /// Unset, dangling, out of its time span, or not in a mode that reads
    /// one — the effect degrades to its labelled no-op, never a fault.
    Absent,
    /// The reference points at the layer the effect is **on**, so
    /// the input is that effect's own input at its point in the stack. No
    /// second render happens: `run_ops` binds the texture it is already
    /// carrying. On an adjustment layer that texture is the composite of
    /// everything below, which is the only picture an adjustment layer has —
    /// so a Lens flare added to one finds the lights in the footage beneath
    /// it without being pointed anywhere.
    ThisLayer,
    /// A Depth row on an adjustment layer pointed at itself, with 3D layers
    /// below it: how far the layers below are from the camera, metres, as the
    /// comp draws them. Made beside the composite below, so only an effect that
    /// asks for it pays. Carries the comp's pixels per metre.
    Below(f64, bool),
    /// The picture an effect above this one in the same stack made, wired into
    /// this one's Matte. `run_ops` keeps it from when that effect ran.
    EffectOutput(uuid::Uuid),
    /// The key a Correction above this one made, wired into this one's Matte.
    EffectKey(uuid::Uuid),
    /// Another layer, rendered alone at this raster.
    Layer(DofInputDraw),
    /// One op's whole list of layers, for an effect with more than one layer
    /// row: an entry per row in declaration order, unset ones included. Still
    /// one slot for the op, however long the list is.
    ///
    /// Clone to points lays its list out itself: a picture for each layer at
    /// each moment a stamp may show, or one for each clone, with an absent
    /// entry where the layer is not there at that moment.
    Several(Vec<LayerInputDraw>),
    /// Clone to points' list, left to be made during the render. Its points
    /// come from an effect above that makes them on the card, and its copies
    /// are numbered, so how many renders there are is not known until that
    /// stream exists. The realiser asks the builder again then
    /// ([`crate::build::late_clone_pictures`]).
    Late(Box<LateClones>),
}

pub struct LateClones {
    /// The document the walk read. Inside a copy of a graphics template that
    /// is the copy's own, not the frame's.
    pub doc: std::sync::Arc<lumit_core::model::Document>,
    pub comp: uuid::Uuid,
    pub owner: uuid::Uuid,
    pub effect: uuid::Uuid,
    /// The comp time the walk was at, and the frame's own time there.
    pub t: f64,
    pub frame_t: f64,
    /// The comps above this one, so one that shows itself still stops.
    pub visited: Vec<uuid::Uuid>,
    /// Which copy of how many the walk itself was rendered as.
    pub clone: (u32, u32),
    pub sampled: bool,
}

/// A layer-input's nested comp render — the [`DrawSource::Nested`]
/// shape, boxed onto [`DofInputDraw`].
pub struct NestedInputDraw {
    pub width: u32,
    pub height: u32,
    pub background: [f64; 4],
    pub draws: Vec<CompLayerDraw>,
    pub camera: Option<lumit_core::model::CameraPose>,
    /// The nested frame's own content name, as for
    /// [`DrawSource::Nested::key`]; `None` realises it every time.
    pub key: Option<u128>,
    /// How many of the comp's pixels make a metre, off its camera.
    pub px_per_metre: f64,
    /// What to draw of the comp's 3D layers instead of its picture: their
    /// distance from its camera, for a lens effect's Depth row, or another
    /// pass, for a Scene pass or a Part matte. `None` is its picture.
    pub read: Option<lumit_core::fx::effects::scene_pass::SceneRead>,
    /// Also hand over the 3D layers themselves, for rays to meet: a Depth row
    /// naming its own layer's precomp, on an effect that traces rays.
    pub trace_layers: bool,
    pub paint: Vec<lumit_core::paint::PaintStroke>,
    pub paint_time: f64,
    pub mask_cov: Option<(Bytes, u32, u32)>,
}

impl NestedInputDraw {
    pub(crate) fn reads_depth(&self) -> bool {
        use lumit_core::fx::effects::scene_pass::PassKind;
        self.read
            .as_ref()
            .is_some_and(|r| r.pass == PassKind::Depth)
    }
}

/// One node graph's picture as plain data (docs/impl/node-graph-comp.md §2.3):
/// the steps to walk, in an order where a step's inputs are always earlier
/// than the step itself, and which one the Output shows.
///
/// # In plain terms
///
/// A node graph composition has boxes and wires instead of layers, so it needs
/// its own middle step. This is it: the same honest description a draw list is,
/// with one entry per box the Output can reach. Nothing here touches the
/// graphics card. [`crate::realise::Realiser::realise_graph`] walks it and
/// keeps one texture per step.
pub struct GraphDraw {
    /// The graph's own frame in logical pixels, whatever raster it is walked
    /// at. Applied as an effect the walk runs at the host layer's raster
    /// instead, and this is then the space the placements are written in.
    pub width: u32,
    pub height: u32,
    /// Only what the Output reaches, in document order with the wires
    /// respected, so an idle branch costs nothing.
    pub steps: Vec<GraphStep>,
    /// How far past the frame a box keeps its picture, in frames past each
    /// edge, with 0 for as far as the widest texture allows.
    pub room: u32,
    /// The step wired into the Output. `None` hands the picture back
    /// unchanged: an Output nothing feeds, a graph this build could not lower,
    /// and the passthrough a dangling Node graph effect degrades to.
    pub output: Option<usize>,
}

/// One box of a [`GraphDraw`], with its inputs named as indices into the same
/// plan's earlier steps. `None` anywhere an input could be is transparent,
/// which is what an unwired socket reads.
pub enum GraphStep {
    /// The first picture Input: the picture handed in from outside, which is
    /// the host layer's when the graph is applied as an effect and transparent
    /// when the comp is viewed on its own.
    Provided,
    /// A further picture Input: a layer rendered alone, on the same carriage a
    /// Light wrap's background plate travels (docs/impl/layer-input.md).
    Picture(LayerInputDraw),
    /// A project item at default placement, realised alone into the graph's
    /// frame - the synthetic layer of §2.1.
    Read(Box<CompLayerDraw>),
    /// A Read's Depth output: the comp it reads as distance, metres.
    SceneDepth(Box<NestedInputDraw>),
    /// One catalogue effect, resolved to plain numbers at this frame. Always
    /// exactly one op: the graph runs each box on its own, so `ops` holds one
    /// entry and the parallel lists hold one slot each.
    Fx {
        /// The picture the op runs on, transparent when nothing is wired.
        input: Option<usize>,
        ops: lumit_core::fx::params::ResolvedStack,
        /// The instance behind each op, as [`CompLayerDraw::fx_ids`] carries
        /// it, so the profiler can name the box that spent the millisecond.
        fx_ids: Vec<uuid::Uuid>,
        /// The step wired into the `matte` socket. The row's own Channel and
        /// Invert still apply, through the carriage they apply on a layer.
        matte: Option<usize>,
        /// The step wired into the effect's first non-matte layer-reference
        /// socket - Light wrap's Background, Texturize's Texture. A second
        /// such row on one effect is not carried: `EffectDef::graph_layer_row`
        /// answers with one parameter, and that is the one the walk binds.
        picture: Option<usize>,
        /// The picture comes down a Depth wire, so it is metres rather than a
        /// picture.
        picture_depth: bool,
        /// 1:1 with the op, as [`CompLayerDraw::lut_files`] is with its stack.
        colour_tables: Vec<Option<crate::colour::TableRequest>>,
        /// 1:1 with the op, as [`CompLayerDraw::flare_lens_files`] is.
        flare_lens_files: Vec<Option<lumit_core::fx::lens::LensSource>>,
        /// What a background analysis filed for this box at this frame: a Roto
        /// brush's matte, or a planes-tier plane. Both describe the **file**
        /// the box reads, which is the footage of the Read its picture comes
        /// from ([`lumit_core::comp_graph::CompGraph::read_behind`]). `None`
        /// on every other box, and wherever nothing has been filed.
        roto: Option<RotoMatteDraw>,
        plane: Option<Box<PlaneDraw>>,
        /// That Read's own step, whose placement the baked picture takes: it
        /// was made from the file's frame, so it is laid in the graph's frame
        /// exactly where the file's picture is.
        baked_from: Option<usize>,
        /// A points box's birth schedule or wired streams, as a layer's points
        /// effects are handed theirs. Empty for every other box.
        points: Vec<lumit_core::fx::points::schedule::PointsSchedule>,
        mask_paths: Vec<lumit_core::mask::MaskPolyline>,
    },
    Merge {
        a: Option<usize>,
        b: Option<usize>,
        /// An index into `BlendMode::ALL`, which is the Mode row's own menu.
        mode: u32,
        /// How much of A is laid on, 0 to 100.
        opacity: f32,
    },
    /// One of several pictures, chosen by a number that keyframes and takes a
    /// wire like any other. Out of range reads transparent, which is what an
    /// unwired socket reads anyway.
    Switch {
        inputs: Vec<Option<usize>>,
        index: i64,
    },
    /// A Node graph box's picture laid on the one it was handed by its Blend
    /// and Mix rows, then dissolved back to it where its Matte is dark. Every other
    /// box runs as one op, which does this itself.
    Dissolve {
        input: Option<usize>,
        output: Option<usize>,
        mode: u32,
        mix: f32,
        matte: Option<usize>,
        /// The Matte row's Channel pick, where the effect has one.
        channel: Option<u32>,
        invert: bool,
    },
}

/// The frame after, for a Precomp on Flow, and how far towards it the picture
/// sits. The realiser makes the picture from the motion between the two.
pub struct NestedFlow {
    pub draws: Vec<CompLayerDraw>,
    pub camera: Option<lumit_core::model::CameraPose>,
    pub key: Option<u128>,
    pub phase: f32,
    pub params: lumit_core::retime::FlowParams,
}

pub enum DrawSource {
    Video(wgpu::Texture, u128),
    Pixels {
        /// The picture itself. A decoded layer with nothing stamped into it
        /// shares the decode's own allocation rather than copying it, which is
        /// why this is a handle (`build`'s `own_shutter_average`).
        rgba: Bytes,
        tex_w: u32,
        tex_h: u32,
        /// How wide `rgba`'s samples are. `Srgb8` is uploaded and then
        /// linearised on the card, as it always was; `LinearF16` is already
        /// scene-linear and already the compositor's own width, so it is
        /// uploaded straight into a working texture and the linearise pass is
        /// skipped rather than made to do nothing.
        format: lumit_media::decode::PixelFormat,
        /// The footage item's OCIO colour space, by the loaded config's
        /// name. `None` — every layer that is not footage, and every
        /// footage item nobody has assigned — is the built-in interpretation
        /// this always did.
        ///
        /// It travels with the pixels rather than being looked up later
        /// because the draw list is flattened: a collapsed Precomp splices
        /// its children in beside their neighbours, so by the time the
        /// realiser sees a draw there is no comp to ask.
        colour_space: Option<String>,
    },
    Nested {
        width: u32,
        height: u32,
        background: [f64; 4],
        draws: Vec<CompLayerDraw>,
        camera: Option<lumit_core::model::CameraPose>,
        /// The nested frame's own content name: the frame key of the
        /// nested comp at this layer time and quality tier, the same whichever
        /// parent asks for it, so the realiser can hand back the texture it
        /// made last time instead of walking `draws` again. `None` — footage
        /// unprobed, a draft render, a held re-render, or a builder with no
        /// keyer — realises it every time. A collapsed Precomp never reaches
        /// here: its inner draws are spliced into the parent's list.
        key: Option<u128>,
        /// The Precomp layer's own paint strokes, stamped into the
        /// nested picture once it has been realised. Every other kind of
        /// layer has its strokes baked into `Pixels` by `build`'s
        /// `pixels_for`; a Precomp has no pixels until it is rendered, so
        /// they travel with the draw and are applied on the other side.
        /// Empty on the overwhelming majority of Precomp layers, which is
        /// the case that costs nothing.
        paint: Vec<lumit_core::paint::PaintStroke>,
        /// The layer time `paint`'s keyed Start and End are read at,
        /// which is the same clock every other animated value on this layer
        /// is read at. Meaningless — and unread — when `paint` is
        /// empty.
        paint_time: f64,
        /// A Precomp on Flow between two frames: the frame after. `draws`
        /// is then the frame before. `None` on every other.
        flow: Option<Box<NestedFlow>>,
        scale: f32,
    },
    /// An adjustment layer's staging point (docs/06 §1.5): no pixels of its
    /// own — the draw's `fx` runs on the composite of every draw before it,
    /// and its placement/opacity/`mask_cov` shape the coverage that
    /// attenuates the result. Only emitted with a live, non-empty stack.
    Adjust,
    /// A **node graph composition** (docs/impl/node-graph-comp.md §2.3): the
    /// whole of such a comp's draw list is one of these at identity placement,
    /// so the Precomp layer arm, the matte arm and the layer-input arm all
    /// reach it through the calls they already make.
    Graph(Box<GraphDraw>),
    /// Volumetric light and smoke (`crate::haze`): the comp's lights that show
    /// in the air and its boxes of smoke, laid over everything below it once that
    /// is composited.
    Haze(crate::haze::HazeLights),
    Model(Box<crate::model::ModelDraw>),
    /// The comp's Environment light (`crate::environment`), at the head of
    /// its list.
    Environment(Box<crate::environment::EnvironmentDraw>),
}

type Make = Box<dyn Fn() -> std::sync::Arc<Vec<u8>> + Send + Sync>;

#[derive(Clone)]
pub struct Bytes(std::sync::Arc<Later>, [u32; 2]);

pub(crate) struct Later {
    made: std::sync::OnceLock<std::sync::Arc<Vec<u8>>>,
    raster: Option<u128>,
    make: Option<Make>,
}

impl Bytes {
    pub(crate) fn raster(name: u128, ready: Option<std::sync::Arc<Vec<u8>>>, make: Make) -> Self {
        let made = ready.map_or_else(std::sync::OnceLock::new, std::sync::OnceLock::from);
        let (raster, make) = (Some(name), Some(make));
        Self(std::sync::Arc::new(Later { made, raster, make }), [0; 2])
    }

    pub(crate) fn with_margin(self, margin: [u32; 2]) -> Self {
        Self(self.0, margin)
    }

    pub(crate) fn margin(&self) -> [u32; 2] {
        self.1
    }

    pub(crate) fn size(&self, (w, h): (u32, u32)) -> (u32, u32) {
        (w + self.1[0] * 2, h + self.1[1] * 2)
    }

    pub(crate) fn made(&self) -> Option<&std::sync::Arc<Vec<u8>>> {
        self.0.made.get()
    }

    pub(crate) fn raster_name(&self) -> Option<u128> {
        self.0.raster
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn made_now(&self) -> &std::sync::Arc<Vec<u8>> {
        self
    }

    pub(crate) fn downgrade(&self) -> std::sync::Weak<Later> {
        std::sync::Arc::downgrade(&self.0)
    }

    pub(crate) fn upgrade(held: &std::sync::Weak<Later>) -> Option<Self> {
        held.upgrade().map(|later| Self(later, [0; 2]))
    }

    pub(crate) fn transient(&self) -> std::sync::Arc<Vec<u8>> {
        match (self.0.made.get(), &self.0.make) {
            (Some(made), _) => std::sync::Arc::clone(made),
            (None, Some(make)) => make(),
            (None, None) => std::sync::Arc::default(),
        }
    }

    pub(crate) fn into_arc(self) -> std::sync::Arc<Vec<u8>> {
        std::sync::Arc::clone(&self)
    }
}

impl From<std::sync::Arc<Vec<u8>>> for Bytes {
    fn from(rgba: std::sync::Arc<Vec<u8>>) -> Self {
        let (made, raster, make) = (rgba.into(), None, None);
        Self(std::sync::Arc::new(Later { made, raster, make }), [0; 2])
    }
}

impl Default for Bytes {
    fn default() -> Self {
        std::sync::Arc::new(Vec::new()).into()
    }
}

impl std::ops::Deref for Bytes {
    type Target = std::sync::Arc<Vec<u8>>;

    fn deref(&self) -> &Self::Target {
        let make = || {
            self.0
                .make
                .as_ref()
                .map_or_else(Default::default, |make| make())
        };
        self.0.made.get_or_init(make)
    }
}

/// The below-stack re-rendered at a held/sample time for a temporal adjustment
/// (Posterize Time, docs/08 §3.25; docs/impl/temporal-rerender.md): the draws
/// beneath the effect's layer, built by `build_comp_draws` at the held comp
/// time `tau`, plus the comp's camera at `tau`. Carried on the adjustment's
/// [`DrawSource::Adjust`] draw so `Realiser::realise` composites the held
/// version in place of the plain below-composite — the same `build_comp_draws`
/// + `realise` export drives, so preview equals export.
pub struct TemporalBelow {
    pub draws: Vec<CompLayerDraw>,
    pub camera: Option<lumit_core::model::CameraPose>,
}

/// The below-stack re-rendered at N sub-frame times for an accumulation motion
/// blur adjustment (docs/08 §3.26; docs/impl/temporal-rerender.md §3): one draw
/// list + camera per shutter sample. `Realiser::realise` renders each, averages
/// the N finished composites with the hardware additive-at-1/N pass
/// ([`lumit_gpu::composite::Compositor::accumulate`]), then blends that average against the
/// plain frame-time below-composite by `mix`, and the result stands in for the
/// below-composite the adjustment's own effects and coverage blend see — the
/// same `render_below_at` (via `below_draws_at`) export drives, so preview equals
/// export. Carried on the adjustment's [`DrawSource::Adjust`] draw; None
/// on every ordinary draw and every non-accumulation adjustment.
pub struct AccumulationBelow {
    /// One below-stack draw list + camera per sub-frame sample time `τ_k`.
    pub samples: Vec<(Vec<CompLayerDraw>, Option<lumit_core::model::CameraPose>)>,
    /// The Blend row's mode, and its Mix, 0..1 (1 = full accumulation blur).
    pub mix: (u32, f32),
    /// **The Matte, scaling Shutter angle per pixel** (docs/08 §2.6).
    /// [`LayerInputDraw::Absent`] is the whole of the old behaviour: equal
    /// weights, one hardware additive pass, byte for byte what it was.
    /// It is carried here rather than on the effect's op because this effect
    /// resolves to no op at all — it orchestrates a re-render — so the matte
    /// carriage `run_ops` walks skips it on both sides.
    pub matte: LayerInputDraw,
    /// The Matte's Channel and Invert, applied by the combine itself:
    /// nothing prepares this matte at the dispatch seam, because there is no
    /// dispatch.
    pub matte_channel: u32,
    pub matte_invert: bool,
    /// Where the frame's own time falls across the open shutter, 0..1
    /// (`AccumulationMbParams::shutter_anchor`): the point a darker matte
    /// shrinks the shutter toward, so black is the unblurred frame.
    pub anchor: f32,
}

pub struct CompLayerDraw {
    /// Which layer of the composition this draw is, so a measured cost can be
    /// put on the right Timeline row (docs/13 §7.1). Nothing about the picture
    /// depends on it — the compositor never reads it — and it is carried
    /// rather than inferred because the draw list is flattened: a collapsed
    /// Precomp splices its children in beside their neighbours, so a draw's
    /// position in the list is not its layer's position in the comp.
    pub layer: uuid::Uuid,
    pub source: DrawSource,
    /// The layer's natural pixel size — transforms act in comp pixels even
    /// when the texture was decoded at a reduced preview resolution.
    pub natural_size: (f32, f32),
    pub position: (f32, f32),
    pub anchor: (f32, f32),
    pub scale: (f32, f32),
    pub rotation_deg: f32,
    pub opacity: f32,
    pub z: f32,
    pub rotation_x_deg: f32,
    pub rotation_y_deg: f32,
    pub three_d: bool,
    /// A 2D layer of a collapsed 3D precomp: drawn through the camera on the
    /// precomp's plane, but like any 2D layer it ends a run of 3D layers, as
    /// in After Effects.
    pub ends_run: bool,
    pub matte: Option<MatteDraw>,
    pub blend: lumit_gpu::composite::Blend,
    /// The comp this draw is composited in blends in display values. Carried
    /// for the reason `colour_space` is: a collapsed Precomp's draws land in
    /// their parent's list, and mix as the parent does.
    pub display_blend: bool,
    /// Layer-space mask coverage (white RGBA, alpha = coverage) for
    /// GPU-sourced layers — Precomps, whose pixels never exist CPU-side.
    pub mask_cov: Option<(Bytes, u32, u32)>,
    /// Parent placement for layers spliced out of a collapsed Precomp
    /// (docs/06 §1.4): multiplied in front of this draw's own placement so
    /// content is resampled once, never twice. From lumit_gpu::composite::place_matrix.
    pub pre: Option<[[f32; 4]; 4]>,
    /// The layer's live effect stack, resolved to plain numbers at this
    /// frame (docs/08; radius already in texture pixels). Applied to the
    /// linear source texture after masks, before the transform.
    pub fx: lumit_core::fx::params::ResolvedStack,
    /// The effect *instance* id behind each op in `fx`, 1:1 and in order
    /// (`lumit_core::fx::resolved::resolve_stack_temporal_named`). Only the profiler
    /// reads it: a measured millisecond has to land on the row of the stack
    /// that spent it, and this is the list the resolve walk itself reported.
    pub fx_ids: Vec<uuid::Uuid>,
    /// Decoded neighbour source frames for a temporal effect (echo etc.),
    /// keyed by frame offset — same sRGB8 form and decoded size as a Pixels
    /// source. Empty unless the stack is temporal.
    pub neighbours: Vec<(i32, std::sync::Arc<Vec<u8>>, u32, u32)>,
    /// The layer's dense forward flow fields `(offset, field)`, one
    /// per neighbour offset a flow-consuming effect asked for — Fast
    /// motion blur (docs/08 §3.2) reads `+1`, Datamosh (§3.12) reads `-1`, and a
    /// stack with both carries both rather than one of them silently doing
    /// nothing. Carried from the decode job, at the size each was filed at.
    /// `conf` is the per-pixel confidence in 0..1 (FX-19) that tapers the
    /// streak; Datamosh reads only `(u, v)`. Empty unless the stack wants one.
    pub flow_fields: Vec<(i32, crate::decode::FlowFieldData)>,
    /// The ordered file paths of the layer's enabled built-in `lut` effects
    /// (docs/08 §3.11; None = unset). Because `resolve_stack` keeps the same
    /// filter and order and a `lut` effect always resolves to exactly one
    /// op, this list is 1:1 and in order with the stack's `lut`
    /// ops — the caller loads each path and passes the parallel `luts` to
    /// `run_ops`. No GPU work happens here; these are just the strings.
    pub colour_tables: Vec<Option<crate::colour::TableRequest>>,
    /// The layer inputs of the layer's enabled built-in `light_wrap` effects
    /// (docs/08 §3.28, docs/impl/layer-input.md) — a *plate*, not a matte, which
    /// is why it is still its own list. Because `resolve_stack` keeps the same
    /// filter and order and the effect always resolves to exactly one op, this
    /// list is 1:1 and in order with the stack's layer-input-consuming ops — the
    /// caller renders each one alone at comp size and passes the parallel
    /// `layer_inputs` to `run_ops`. A [`LayerInputDraw::Layer`] carries the
    /// referenced layer's source pixels; the GPU render happens in
    /// `realise_segment`.
    pub dof_inputs: Vec<LayerInputDraw>,
    /// **Every op's Matte** (docs/08 §2.6): one slot per op whose effect
    /// declares a matte parameter — which is every op — 1:1 and in stack order
    /// with them. [`LayerInputDraw::Absent`] when the row is unset or the
    /// reference is dangling, which runs nothing at all and leaves the effect
    /// exactly as it was before the matte list existed.
    ///
    /// One list for all four meanings: the generic strength dissolve, Depth of
    /// field's depth pass, the Lens flare's source matte, and the blur and
    /// glow's own readings. What differs between them is which parameter the
    /// reference is stored under and who consumes the texture, and the schema's
    /// `MatteRole` answers both — so nothing here needs to know.
    pub mattes: Vec<LayerInputDraw>,
    /// **Every path op's mask** (docs/08 §1.2): one flattened polyline
    /// per [`ParamKind::MaskPath`](lumit_core::fx::schema::ParamKind::MaskPath) **row**
    /// of every op that declares any (the Matte key declares two), in
    /// stack order and then declaration order within an op — the same
    /// one-predicate, one-order rule [`Self::mattes`] follows, with its own
    /// counter because its predicate is a different one (most effects take a
    /// matte; almost none takes a path).
    ///
    /// Flattened here rather than on the GPU because it is geometry, not
    /// pixels: the vertices are the layer's, and the tolerance is a constant in
    /// px@comp, so the same document at the same frame produces the same
    /// polyline at any preview raster. An empty polyline is the effect's
    /// documented no-op — an unset row, a mask since deleted, a layer with no
    /// masks — and never a fault.
    pub mask_paths: Vec<lumit_core::mask::MaskPolyline>,
    /// **Every Roto brush's matte for this frame** (docs/impl/roto.md
    /// §5): one slot per enabled `roto_brush` op that resolves to an op at all,
    /// in stack order — the same one-predicate, one-order rule the mask paths
    /// follow, with its own counter in `run_ops` because its predicate is a
    /// different one again.
    ///
    /// `None` is the honest passthrough and is what a frame **outside the
    /// propagated span** gets: never a held neighbouring matte, which would be
    /// a wrong answer wearing a right one's face. Also `None` before any
    /// propagation has run, and after the cache folder is deleted.
    ///
    /// A gray8 plane at the **source's own raster**, not this layer's working
    /// one: the matte was solved on the file's frames and the resample
    /// into the working raster happens on the card, where every other
    /// differently-sized input is fitted.
    pub roto_mattes: Vec<Option<RotoMatteDraw>>,
    /// **Every planes-tier effect's plane for this frame**
    /// (docs/impl/addons.md §6.1): one slot per enabled such op that resolves
    /// to an op at all, in stack order - the same one-predicate, one-order rule
    /// [`Self::roto_mattes`] follows, with its own counter in `run_ops` because
    /// its predicate is a different one again.
    ///
    /// `None` is the honest passthrough and is what a frame **outside the
    /// analysed span** gets, along with a frame before any Analyse and a
    /// machine with no model pack installed.
    ///
    /// At the **model's** own raster, which is neither the source's nor this
    /// layer's working one: the model answered at a few hundred pixels on the
    /// long side and produced nothing finer, so the resample into the working
    /// raster happens on the card where every other differently-sized input is
    /// fitted.
    pub planes: Vec<Option<PlaneDraw>>,
    /// **Every points producer's birth schedule** (points-stream.md §3.3): one
    /// per op whose effect declares a `Points` output — Particulate alone in
    /// v1 — 1:1 and in stack order with them, the same one-predicate, one-order
    /// rule the mask paths follow.
    ///
    /// It is here for the mask path's reason and one more of its own: neither
    /// half of it is a number anybody typed. The layer's own clock is not a
    /// control, and the schedule is the *whole history* of the Emit rate track
    /// rather than its value at this frame, so the resolved bag — one evaluated
    /// number per declared row — has nowhere to put either. Scanned here
    /// because this is the only place that holds a layer's timing beside its
    /// stored tracks. A default schedule is the documented passthrough.
    pub points_schedules: Vec<lumit_core::fx::points::schedule::PointsSchedule>,
    /// **Every Node graph effect's plan** (docs/impl/node-graph-comp.md §2.4):
    /// one per enabled `node_graph` op, in stack order, holding the graph that
    /// op applies already lowered to steps - the same one-predicate, one-order
    /// rule the depth inputs follow, with its own counter in `run_ops` because
    /// its predicate is a different one again.
    ///
    /// The realiser turns each into a closure and hands the list to `run_ops`,
    /// which calls the k-th one where the k-th `node_graph` op would have
    /// dispatched a kernel. A plan whose `output` is `None` - a comp that is
    /// missing, is not a node graph, or is already on the visited path - hands
    /// the picture back unchanged, which is the degrade a dangling reference
    /// gets everywhere else. Empty on every layer that applies no graph, which
    /// is almost all of them.
    pub graph_fx: Vec<GraphDraw>,
    /// The lens each of the layer's enabled built-in lens effects reads other
    /// than its Lens row (a kept lens or a Lens file), 1:1 with the stack's
    /// lens ops, `None` for the Lens row. The caller reads and hashes each and
    /// passes the parallel `flare_lens` texts to `run_ops`; a missing or
    /// unreadable file degrades to the picked library lens (labelled fallback).
    pub flare_lens_files: Vec<Option<lumit_core::fx::lens::LensSource>>,
    /// The raster width this layer's `fx` were RESOLVED against, when it
    /// can differ from the raster they will RUN on — set for
    /// Adjust layers (the comp width; their stack runs on the render
    /// target, which reduced-resolution preview shrinks), `None` when the
    /// resolve factor already matches (footage layers scale by their
    /// decode). The realise walk divides its target width by this and
    /// rescales every px-dimensioned resolved field
    /// (`ResolvedStack::rescale_spatial`) so px@comp parameters land where
    /// the user put them at every preview resolution.
    pub fx_ref_width: Option<f32>,
    /// The content name of the picture `fx` runs on: what the source is (the
    /// decode job's identity for footage, the colour and size for a solid, the
    /// kept raster's name for text and shapes), plus the masks and paint baked
    /// into it and its raster size. The per-effect cache names each op's
    /// output from this; a nested comp's is its own frame key; `None` (a layer
    /// with a puppet, an adjustment's composite) runs the stack uncached.
    /// Never the pixels themselves: naming by identity is what keeps a build
    /// free of hashing a frame's worth of bytes.
    pub fx_input_key: Option<u128>,
    /// Per-layer motion-blur sub-frame placements (docs/06 §4): the
    /// layer's own transform re-evaluated across the open shutter. Empty unless
    /// the comp master and the layer switch are both on (and samples ≥ 2), in
    /// which case the compositor draws the layer's SAME texture at each of
    /// these and averages them into one smeared layer; the single-placement
    /// fields above stay the frame-time (k=0-ish) representative placement.
    pub mb: Vec<lumit_gpu::composite::MbSample>,
    /// The comp's Light layers that shade this one (docs/06), already
    /// reduced to comp-pixel rectangles. Empty unless the comp holds lights
    /// and this layer's Accepts lights switch is on — and empty means the
    /// lighting pass never runs, which is how a comp without lights renders
    /// byte-for-byte as it did before lighting existed.
    pub lights: Vec<lumit_gpu::fx::lighting::LightingLight>,
    /// How this layer takes those lights, its Material options. The realiser
    /// puts the eye in.
    pub material: lumit_gpu::fx::lighting::LightingMaterial,
    /// The below-stack re-rendered at a held time for a temporal adjustment
    /// (Posterize Time, docs/08 §3.25). Some only on an adjustment
    /// [`DrawSource::Adjust`] draw whose stack holds a Posterize Time effect
    /// scoped to *everything below*: `realise` then composites this held
    /// version (with the adjustment's own remaining effects) in place of the
    /// plain below-composite, blended by the adjustment's coverage. None on
    /// every ordinary draw, so nothing changes when no temporal effect is live.
    pub temporal_below: Option<TemporalBelow>,
    /// The below-stack re-rendered at N sub-frame times for accumulation motion
    /// blur (docs/08 §3.26). Some only on an adjustment [`DrawSource::Adjust`]
    /// draw whose stack holds a live accumulation MB effect: `realise` averages
    /// the N finished composites and blends by `mix`, standing in for the plain
    /// below-composite. Takes precedence over `temporal_below` when both are set
    /// (one temporal re-render per adjustment in v1). None on every ordinary draw.
    pub accumulation_below: Option<AccumulationBelow>,
    /// **The picture a flow-consuming effect on a layer with no footage
    /// measures against** (docs/08 §3.2): this layer's own stack rebuilt
    /// at each neighbour time, as `(offset, draws, camera)` in ascending offset
    /// order.
    ///
    /// Motion blur and Datamosh want per-pixel motion, and the decode
    /// worker can only measure it between decoded source frames — which an
    /// **adjustment layer** (whose picture is the composite of everything
    /// below it) and a **Precomp layer** (whose picture is a comp render) do
    /// not have. Both do have a picture that can be built again at another
    /// moment, which is what this is: for an adjustment, the below-stack at
    /// `t + offset·dt` through the same `below_draws_at` Posterize and
    /// accumulation motion blur use; for a Precomp, the nested comp's own draw
    /// list at the neighbour layer time.
    ///
    /// `realise` renders each at the raster the layer's own picture is at,
    /// measures the motion between the two on the card, and hands the field to
    /// the effect exactly as a footage layer's decoded field is handed over. One
    /// entry per offset the stack asked for (`stack_flow_neighbours`), so a
    /// stack holding both consumers gets both measurements and neither silently
    /// takes the other's.
    ///
    /// The same pictures are the neighbour frames of any other temporal effect
    /// on these two kinds (Echo, a plugin that reads the frames either side),
    /// so the list covers the stack's whole window. The last field is the
    /// key each field measured against that picture is filed under, and how
    /// it is wanted: only those are measured (Denoise with Follow motion off
    /// is handed one of no motion instead), and an Echo pays for the render
    /// and nothing else. A key is the picture's own offset, or on the frame
    /// before a cut the other side's turned round
    /// (`rebuild_offsets`).
    ///
    /// Empty on every layer whose motion the decode worker can measure and on
    /// every layer that asks for none, which is almost all of them.
    #[allow(clippy::type_complexity)]
    pub flow_below: Vec<(
        i32,
        Vec<CompLayerDraw>,
        Option<lumit_core::model::CameraPose>,
        Vec<(i32, lumit_core::fx::temporal::FlowWant)>,
    )>,
    /// What a Particulate in the scene takes from the comp beyond its rows.
    /// `None` on every other layer.
    pub in_scene: Option<crate::realise::scene::Carried>,
}

impl CompLayerDraw {
    /// A draw that covers the whole comp and stands for none of its layers:
    /// the haze's and the environment's.
    pub(crate) fn over_comp(comp: &lumit_core::model::Composition, source: DrawSource) -> Self {
        let (w, h) = (comp.width as f32, comp.height as f32);
        Self {
            layer: comp.id,
            source,
            natural_size: (w, h),
            position: (w * 0.5, h * 0.5),
            anchor: (w * 0.5, h * 0.5),
            scale: (100.0, 100.0),
            rotation_deg: 0.0,
            opacity: 100.0,
            z: 0.0,
            rotation_x_deg: 0.0,
            rotation_y_deg: 0.0,
            three_d: false,
            ends_run: false,
            matte: None,
            display_blend: false,
            blend: lumit_gpu::composite::Blend::Normal,
            mask_cov: None,
            pre: None,
            fx: Default::default(),
            fx_ids: Vec::new(),
            neighbours: Vec::new(),
            flow_fields: Vec::new(),
            colour_tables: Vec::new(),
            dof_inputs: Vec::new(),
            mattes: Vec::new(),
            mask_paths: Vec::new(),
            roto_mattes: Vec::new(),
            planes: Vec::new(),
            points_schedules: Vec::new(),
            flare_lens_files: Vec::new(),
            graph_fx: Vec::new(),
            fx_ref_width: None,
            fx_input_key: None,
            mb: Vec::new(),
            lights: Vec::new(),
            material: Default::default(),
            temporal_below: None,
            accumulation_below: None,
            flow_below: Vec::new(),
            in_scene: None,
        }
    }
}

impl CompLayerDraw {
    /// Whether its picture's colour already has its alpha in it: all but a
    /// source's own pixels, which come with theirs apart.
    pub(crate) fn premultiplied(&self) -> bool {
        !matches!(
            self.source,
            DrawSource::Pixels { .. } | DrawSource::Video(..)
        )
    }

    pub(crate) fn picture_premultiplied(&self, in_space: bool) -> bool {
        self.premultiplied()
            || !self.fx.is_empty()
            || !self.lights.is_empty()
            || self.material.casts_shadows != lumit_gpu::fx::lighting::LightingShadows::Off
            || (self.three_d && in_space)
    }

    /// Whether this draw reads the comp's picture away from its own pixels,
    /// so a frame with it can't be drawn as a cropped region: an adjustment
    /// layer, the haze, the environment, a motion-blurred layer, or a 3D
    /// model's glass.
    pub(crate) fn needs_whole_frame(&self) -> bool {
        matches!(
            self.source,
            DrawSource::Adjust | DrawSource::Haze(_) | DrawSource::Environment(_)
        ) || !self.mb.is_empty()
            || crate::model_layer::glass(self).is_some()
    }
}
