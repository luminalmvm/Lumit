use super::*;
use lumit_core::anim::Property;
use lumit_core::model::{
    Composition, Document, Layer, LayerKind, LinearColour, Switches, TextDocument, TransformGroup,
};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use std::collections::HashMap;
use uuid::Uuid;

pub(crate) fn text_layer(x: f64) -> Layer {
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "t".into(),
        kind: LayerKind::Text {
            document: TextDocument {
                text: "hello".into(),
                expression: None,
                keys: None,
                number: None,
                size: 48.0,
                fill: LinearColour([1.0, 0.5, 0.2, 1.0]),
                path: None,
                path_offset: lumit_core::anim::Property::zero(),
                animators: Vec::new(),
                style: Default::default(),
                paragraph: Default::default(),
                captions: None,
                extra: serde_json::Map::new(),
            },
        },
        in_point: CompTime(Rational::ZERO),
        out_point: CompTime(Rational::new(10, 1).unwrap()),
        start_offset: CompTime(Rational::ZERO),
        transform: TransformGroup {
            position_x: Property::fixed(x),
            position_y: Property::fixed(60.0),
            ..TransformGroup::default()
        },
        matte: None,
        parent: None,
        label: 0,
        volume_db: lumit_core::anim::Property::zero(),
        pan: lumit_core::anim::Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: Default::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: Default::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        tracking: Default::default(),
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

mod region_of_interest;

fn ramp(from: f64, to: f64) -> Property {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    let key = |time: Rational, value: f64| Keyframe {
        time,
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![
            key(Rational::ZERO, from),
            key(Rational::new(1, 1).unwrap(), to),
        ]),
        extra: serde_json::Map::new(),
    }
}

pub(crate) fn posterize_adjustment(rate: f64) -> Layer {
    let mut post = lumit_core::fx::builtins::instantiate("posterize_time").unwrap();
    for p in &mut post.params {
        if p.id == "rate" {
            p.value = lumit_core::model::EffectValue::Float(Property::fixed(rate));
        }
    }
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "posterize".into(),
        kind: LayerKind::Adjustment,
        in_point: CompTime(Rational::ZERO),
        out_point: CompTime(Rational::new(10, 1).unwrap()),
        start_offset: CompTime(Rational::ZERO),
        transform: TransformGroup::default(),
        matte: None,
        parent: None,
        label: 0,
        volume_db: lumit_core::anim::Property::zero(),
        pan: lumit_core::anim::Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: Default::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: Default::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        tracking: Default::default(),
        effects: vec![post],
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

fn posterize_comp() -> Composition {
    let mut text = text_layer(0.0);
    text.transform.position_x = ramp(0.0, 100.0);
    Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name: "c".into(),
        width: 320,
        height: 180,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: LinearColour([0.1, 0.1, 0.1, 1.0]),
        work_area: None,
        layers: vec![posterize_adjustment(10.0), text],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    }
}

#[test]
fn a_held_layer_keeps_its_parent_above_the_adjustment() {
    let mut comp = posterize_comp();
    let parent = text_layer(40.0);
    comp.layers[1].parent = Some(parent.id);
    let (held, moving) = (comp.layers[1].id, parent.id);
    comp.layers.insert(0, parent);
    let doc = std::sync::Arc::new(Document::new());
    let (pixels, mut visited) = (HashMap::new(), vec![comp.id]);
    let draws = build_comp_draws(&doc, &comp, 0.35, &pixels, &mut visited);
    let below = draws
        .iter()
        .find_map(|d| d.temporal_below.as_ref())
        .unwrap();
    assert!(below
        .draws
        .iter()
        .any(|d| d.layer == held && d.pre.is_some()));
    assert!(below.draws.iter().all(|d| d.layer != moving));
}

#[test]
fn soloing_a_time_adjustment_keeps_the_layers_below_it_hidden() {
    let doc = std::sync::Arc::new(Document::new());
    for (soloed, shown) in [(vec![0], 0), (vec![0, 1], 1), (Vec::new(), 1)] {
        let mut comp = posterize_comp();
        for idx in soloed {
            comp.layers[idx].switches.solo = true;
        }
        let (pixels, mut visited) = (HashMap::new(), vec![comp.id]);
        let draws = build_comp_draws(&doc, &comp, 0.35, &pixels, &mut visited);
        let mut below = draws.iter().filter_map(|d| d.temporal_below.as_ref());
        assert_eq!(below.next().unwrap().draws.len(), shown);
    }
}

pub(super) fn accumulation_adjustment(samples: f64) -> Layer {
    let mut e = lumit_core::fx::builtins::instantiate("accumulation_mb").unwrap();
    for p in &mut e.params {
        if p.id == "samples" {
            p.value = lumit_core::model::EffectValue::Float(Property::fixed(samples));
        }
    }
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "accumulation".into(),
        kind: LayerKind::Adjustment,
        in_point: CompTime(Rational::ZERO),
        out_point: CompTime(Rational::new(10, 1).unwrap()),
        start_offset: CompTime(Rational::ZERO),
        transform: TransformGroup::default(),
        matte: None,
        parent: None,
        label: 0,
        volume_db: lumit_core::anim::Property::zero(),
        pan: lumit_core::anim::Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: Default::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: Default::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        tracking: Default::default(),
        effects: vec![e],
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

pub(crate) fn comp_with(fps: u32, layers: Vec<Layer>) -> Composition {
    Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name: "c".into(),
        width: 320,
        height: 180,
        frame_rate: FrameRate::new(fps, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: LinearColour([0.1, 0.1, 0.1, 1.0]),
        work_area: None,
        layers,
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    }
}

fn flow_adjustment(names: &[&str]) -> Layer {
    let mut l = accumulation_adjustment(4.0);
    l.name = "flow".into();
    l.effects = names
        .iter()
        .map(|n| lumit_core::fx::builtins::instantiate(n).unwrap())
        .collect();
    l
}

fn sweeping_text(per_second: f64) -> Layer {
    let mut text = text_layer(0.0);
    text.transform.position_x = ramp(0.0, per_second);
    text
}

struct FlowRig {
    ctx: lumit_gpu::test_support::Lease,
    lut_cache: std::cell::RefCell<crate::fxops::LutCache>,
    fx_cache: std::cell::RefCell<crate::fxops::FxCache>,
    flow: std::cell::RefCell<crate::realise::CompositeFlow>,
}

impl FlowRig {
    fn new() -> Option<Self> {
        let ctx = lumit_gpu::test_support::lease()?;
        Some(FlowRig {
            ctx,
            lut_cache: std::cell::RefCell::new(crate::fxops::LutCache::default()),
            fx_cache: std::cell::RefCell::new(crate::fxops::FxCache::default()),
            flow: std::cell::RefCell::new(crate::realise::CompositeFlow::default()),
        })
    }

    fn realiser(&self) -> Realiser<'_> {
        Realiser {
            ctx: self.ctx.clone_handle(),
            engine: self.ctx.colour(),
            compositor: self.ctx.compositor(),
            fx: self.ctx.fx(),
            lut_cache: &self.lut_cache,
            fx_cache: &self.fx_cache,
            render_scale: 1.0,
            samples: 1,
            profiler: None,
            colour_inputs: None,
            colour_config: None,
            flow: Some(&self.flow),
            late_clones: None,
            graph_reach: None,
        }
    }

    fn render(&self, doc: &Document, comp: &Composition, t: f64) -> Vec<u8> {
        self.render_with(doc, comp, t, &HashMap::new())
    }

    fn render_with(
        &self,
        doc: &Document,
        comp: &Composition,
        t: f64,
        pixels: &HashMap<Uuid, &CompLayerPixels>,
    ) -> Vec<u8> {
        let mut v = vec![comp.id];
        let draws = build_comp_draws(&std::sync::Arc::new(doc.clone()), comp, t, pixels, &mut v);
        let tex = self.realiser().realise(
            comp.camera_pose(t),
            comp.width,
            comp.height,
            comp.background.0.map(f64::from),
            &draws,
        );
        self.ctx
            .colour()
            .readback8(
                &self.ctx,
                &self
                    .ctx
                    .colour()
                    .display(&self.ctx, &tex, lumit_gpu::DisplayParams::NEUTRAL),
            )
            .unwrap()
    }
}

fn lit_columns(px: &[u8], w: usize, h: usize) -> usize {
    let floor = px[0].saturating_add(15);
    (0..w)
        .filter(|&x| (0..h).any(|y| px[(y * w + x) * 4] > floor))
        .count()
}

struct Previous(&'static lumit_core::fx::schema::EffectSchema);

impl lumit_core::fx::registry::EffectDef for Previous {
    fn schema(&self) -> &'static lumit_core::fx::schema::EffectSchema {
        self.0
    }
    fn apply_cpu_temporal(
        &self,
        _inst: Uuid,
        _lt: f64,
        rgba: &mut [f32],
        _w: u32,
        _h: u32,
        _p: lumit_core::fx::params::Params<'_>,
        neighbours: &[(i32, &[f32])],
    ) {
        if let Some((_, previous)) = neighbours.iter().find(|(o, _)| *o == -1) {
            rgba.copy_from_slice(previous);
        }
    }
}

pub(super) fn previous_frame_effect() -> lumit_core::model::EffectInstance {
    const NAME: &str = "ofx:test.build.previous";
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| {
        let schema = Box::leak(Box::new(lumit_core::fx::schema::EffectSchema {
            match_name: NAME,
            label: "Previous frame",
            version: 1,
            category: lumit_core::fx::schema::FxCategory::Utility,
            traits: lumit_core::fx::schema::EffectTraits {
                cost: lumit_core::fx::schema::CostClass::Heavy,
                roi: lumit_core::fx::schema::Roi::FullFrame,
                temporal: &[-1, 0, 1],
                premultiplied: true,
                seeded: false,
                beat_input: false,
            },
            params: &[],
            groups: &[],
            enabled_when: &[],
            matte: lumit_core::fx::schema::MatteRole::None,
        }));
        assert!(crate::gpufx::ofx::register(Box::leak(Box::new(Previous(
            schema
        )))));
    });
    lumit_core::fx::builtins::instantiate(NAME).unwrap()
}

// A clip that fills the frame, and the item and probe the planner reads
// it by: 10 fps, the rate of the comps here, so a comp frame is a source
// frame.
pub(crate) fn clip(doc: &mut Document) -> (Layer, HashMap<Uuid, crate::source::SourceProbe>) {
    use lumit_core::model::{FootageItem, MediaRef, ProjectItem};
    let item = Uuid::now_v7();
    doc.items.push(ProjectItem::Footage(FootageItem {
        sequence: None,
        id: item,
        name: "f".into(),
        media: MediaRef {
            relative_path: "f.mp4".into(),
            absolute_path: "/f.mp4".into(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        extra: serde_json::Map::new(),
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    }));
    let mut l = text_layer(0.0);
    l.kind = LayerKind::Footage { item };
    l.transform.position_y = Property::fixed(0.0);
    let probe = crate::source::SourceProbe::Video {
        fps: 10.0,
        width: 320,
        height: 180,
        frames: 100,
        audio: false,
    };
    (l, [(item, probe)].into_iter().collect())
}

fn decoded(job: &crate::decode::CompJob) -> CompLayerPixels {
    use crate::decode::Cut;
    let flat = |rgb: [u8; 3]| CompLayerPixels {
        layer: job.layer,
        at: job.at,
        elsewhere: Vec::new(),
        width: 8,
        height: 8,
        source: crate::decode::source::DecodedSource::Host(
            [rgb[0], rgb[1], rgb[2], 255].repeat(64).into(),
        ),
        format: lumit_media::decode::PixelFormat::Srgb8,
        natural_w: 320,
        natural_h: 180,
        temporal: Vec::new(),
        flow_fields: Vec::new(),
        shutter: Vec::new(),
        source_key: 0,
        source_frame: 0,
        blend: None,
    };
    let neighbour = || Arc::clone(flat(ORANGE).source.host().unwrap());
    let moment = || Some(Box::new(flat(ORANGE)));
    let mut lp = flat(GREY);
    lp.temporal = job
        .temporal
        .iter()
        .map(|(o, _)| (*o, neighbour()))
        .collect();
    lp.shutter = job.shutter.iter().map(|s| (s.offset, moment())).collect();
    for cut in &job.cuts {
        match cut {
            Cut::Neighbour(o, _) => lp.temporal.push((*o, neighbour())),
            Cut::Moment(o, clip) => lp.shutter.push((*o, clip.as_ref().and_then(|_| moment()))),
            Cut::Under(..) => {}
        }
    }
    lp
}
const GREY: [u8; 3] = [60, 60, 60];
const ORANGE: [u8; 3] = [230, 120, 20];

fn clip_colour(draws: &[CompLayerDraw]) -> [u8; 3] {
    match &draws.first().expect("the clip draws").source {
        DrawSource::Pixels { rgba, .. } => [rgba[0], rgba[1], rgba[2]],
        DrawSource::Graph(plan) => match plan.steps.first() {
            Some(crate::graph_draw::GraphStep::Read(read)) => {
                clip_colour(std::slice::from_ref(&**read))
            }
            _ => panic!("the graph reads a clip"),
        },
        DrawSource::Nested { draws, .. } => clip_colour(draws),
        _ => panic!("a clip draws from decoded pixels"),
    }
}

fn centre_red(px: &[u8]) -> u8 {
    px[(90 * 320 + 160) * 4]
}

mod compositing;
mod lighting;
mod neighbours;

#[test]
fn a_shutter_sample_draws_a_shape_as_large_as_the_camera_above_shows_it() {
    use lumit_core::mask::{BezierPath, Vertex};
    let mut camera = accumulation_adjustment(1.0);
    camera.effects.clear();
    camera.transform.position_x = Property::fixed(160.0);
    camera.transform.position_y = Property::fixed(90.0);
    camera.transform.position_z = Property::fixed(-20.0);
    camera.kind = LayerKind::Camera {
        zoom: Property::fixed(400.0),
        solve_link: None,
        correction_base: None,
        options: Box::new(lumit_core::camera_options::CameraOptions::fresh(
            400.0,
            (160.0, 90.0, 0.0),
        )),
    };
    let corner = |x: f64, y: f64| Vertex {
        pos: (x, y),
        tan_in: (0.0, 0.0),
        tan_out: (0.0, 0.0),
    };
    let path = BezierPath {
        vertices: vec![corner(0.0, 0.0), corner(100.0, 0.0), corner(100.0, 100.0)],
        closed: true,
    };
    let contents = vec![lumit_core::shape::modifier::ShapeEntry::Item(
        lumit_core::shape::ShapeItem::filled("Art", path, LinearColour([1.0; 4])),
    )];
    let mut art = accumulation_adjustment(1.0);
    art.effects.clear();
    art.kind = LayerKind::Shape { contents };
    art.switches.three_d = true;
    art.transform.anchor_x = Property::fixed(50.0);
    art.transform.anchor_y = Property::fixed(50.0);
    art.transform.position_x = Property::fixed(160.0);
    art.transform.position_y = Property::fixed(90.0);
    let comp = comp_with(30, vec![camera, accumulation_adjustment(8.0), art]);
    let mut doc = Document::new();
    doc.items.push(lumit_core::model::ProjectItem::Composition(
        comp.clone().into(),
    ));
    let doc = Arc::new(doc);
    let detail = |draws: &[CompLayerDraw]| {
        draws.iter().find_map(|d| match &d.source {
            DrawSource::Pixels { tex_w, .. } => Some(*tex_w as f32 / d.natural_size.0),
            _ => None,
        })
    };
    let frame = build_comp_draws(&doc, &comp, 1.0, &HashMap::new(), &mut vec![comp.id]);
    let below = &comp.layers[2..];
    let none = HashMap::new();
    let (sample, _) = below_draws_at(
        &doc,
        &comp,
        below,
        1.0,
        1.0,
        None,
        &none,
        &mut vec![comp.id],
    );
    let drawn = detail(&frame).unwrap();
    assert!(drawn > 10.0, "drawn at the camera's zoom, {drawn}");
    let sample = detail(&sample).unwrap();
    assert!((sample - drawn).abs() < 0.01, "{sample} against {drawn}");
}
