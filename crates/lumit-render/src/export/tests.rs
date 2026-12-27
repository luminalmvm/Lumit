mod delivery;
use super::*;
use lumit_media::encode::VideoCodec;

/// A 30 fps, 5 s solid comp — the smallest document a real export can run
/// against (mirrors the headless tests' builder; modules cannot share test
/// helpers without exporting them, and exporting a test helper is worse).
pub(super) fn solid_doc(w: u32, h: u32) -> (Arc<Document>, Uuid) {
    use lumit_core::model::{
        Composition, LayerKind, LinearColour, ProjectItem, SolidDef, Switches,
    };
    use lumit_core::time::{CompTime, Duration as CompDuration, FrameRate, Rational};
    let mut doc = Document::new();
    let solid_id = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: solid_id,
        name: "Solid".into(),
        colour: LinearColour([0.9, 0.2, 0.1, 1.0]),
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
    let comp_id = Uuid::now_v7();
    let comp = Composition {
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
        id: comp_id,
        name: "Scene".into(),
        width: w,
        height: h,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: CompDuration(Rational::new(5, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![lumit_core::model::Layer {
            graph: Default::default(),
            markers: Vec::new(),
            id: Uuid::now_v7(),
            name: "Solid".into(),
            kind: LayerKind::Solid { def: solid_id },
            in_point: CompTime(Rational::new(0, 1).unwrap()),
            out_point: CompTime(Rational::new(5, 1).unwrap()),
            start_offset: CompTime(Rational::new(0, 1).unwrap()),
            transform: Default::default(),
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
            effects: Vec::new(),
            styles: Vec::new(),
            switches: Switches::default(),
            extra: serde_json::Map::new(),
        }],
        markers: Vec::new(),
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), comp_id)
}

/// [`solid_doc`] with a top-to-bottom Gradient over it: a smooth ramp in
/// scene-linear float, which is the only kind of picture that can show
/// whether a sixteen-bit export is really sixteen bits.
fn gradient_doc(w: u32, h: u32) -> (Arc<Document>, Uuid) {
    let (doc, comp_id) = solid_doc(w, h);
    let mut doc = Document::clone(&doc);
    let mut fx = lumit_core::fx::builtins::instantiate("gradient").expect("gradient is a built-in");
    for p in &mut fx.params {
        let set = match p.id.as_str() {
            "start_x" | "start_y" | "end_x" => 0.0,
            "end_y" => f64::from(h),
            _ => continue,
        };
        p.value = lumit_core::model::EffectValue::Float(lumit_core::anim::Property::fixed(set));
    }
    if let Some(comp) = doc.comp_mut(comp_id) {
        comp.layers[0].effects.push(fx.clone());
    }
    (Arc::new(doc), comp_id)
}

pub(super) fn spec(format: ExportFormat, w: u32, h: u32) -> ExportSpec {
    ExportSpec {
        format,
        target: Some((w, h)),
        include_audio: false,
        ..ExportSpec::default()
    }
}

/// Run an export to completion on this thread, skipping (Ok(None)) on a
/// machine with no GPU adapter — the lavapipe convention.
pub(super) fn run_now(
    doc: &Arc<Document>,
    comp: Uuid,
    path: &std::path::Path,
    spec: &ExportSpec,
) -> Option<Result<(), String>> {
    let (tx, _rx) = channel();
    let cancel = AtomicBool::new(false);
    match run(
        doc,
        comp,
        &[],
        path,
        spec,
        &tx,
        &cancel,
        &AtomicBool::new(false),
        &mut Vec::new(),
    ) {
        Err(e) if e.starts_with("export renderer:") => {
            lumit_gpu::no_adapter();
            None
        }
        other => Some(other),
    }
}

#[test]
fn an_explicit_range_exports_exactly_its_frames_as_stills() {
    let (doc, comp) = solid_doc(32, 16);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    let mut sp = spec(
        ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
        32,
        16,
    );
    sp.range = Some((10, 20));
    let Some(result) = run_now(&doc, comp, &path, &sp) else {
        return;
    };
    result.expect("export runs");
    for n in 1..=10 {
        assert!(
            lumit_media::encode::sequence_frame_path(&path, n).exists(),
            "frame {n} missing"
        );
    }
    assert!(
        !lumit_media::encode::sequence_frame_path(&path, 11).exists(),
        "ten frames were asked for, ten written"
    );
}

/// The derived Rec.709 RGB→XYZ matrix against the one BT.709 prints. The
/// matrices are worked out from the published chromaticities rather than
/// typed in, so this is the check that the derivation — and therefore
/// every colour value below — is the standard's and not an invention.
#[test]
fn the_derived_primaries_matrices_match_the_published_ones() {
    let close = |got: [[f64; 3]; 3], want: [[f64; 3]; 3], tol: f64, what: &str| {
        for r in 0..3 {
            for c in 0..3 {
                assert!(
                    (got[r][c] - want[r][c]).abs() < tol,
                    "{what}[{r}][{c}]: {} vs published {}",
                    got[r][c],
                    want[r][c]
                );
            }
        }
    };
    // ITU-R BT.709-6, §1.4.1 (the four-figure matrix it prints).
    close(
        rgb_to_xyz(&REC709_PRIMARIES),
        [
            [0.4124, 0.3576, 0.1805],
            [0.2126, 0.7152, 0.0722],
            [0.0193, 0.1192, 0.9505],
        ],
        5e-4,
        "Rec.709 RGB→XYZ",
    );
    // ITU-R BT.2020-2.
    close(
        rgb_to_xyz(&REC2020_PRIMARIES),
        [
            [0.6370, 0.1446, 0.1689],
            [0.2627, 0.6780, 0.0593],
            [0.0000, 0.0281, 1.0610],
        ],
        5e-4,
        "Rec.2020 RGB→XYZ",
    );
    // SMPTE EG 432-1 P3-D65, as the ICC "Display P3" profile publishes it.
    close(
        rgb_to_xyz(&DISPLAY_P3_PRIMARIES),
        [
            [0.4866, 0.2657, 0.1982],
            [0.2290, 0.6917, 0.0793],
            [0.0000, 0.0451, 1.0439],
        ],
        5e-4,
        "Display P3 RGB→XYZ",
    );
    // And the composed 709→2020 matrix against ITU-R BT.2087-0's own.
    close(
        primaries_change(&REC709_PRIMARIES, &REC2020_PRIMARIES),
        [
            [0.6274, 0.3293, 0.0433],
            [0.0691, 0.9195, 0.0114],
            [0.0164, 0.0880, 0.8956],
        ],
        5e-4,
        "Rec.709→Rec.2020",
    );
}

#[test]
fn each_colour_space_transforms_known_values() {
    assert!(ColourSpace::SrgbRec709.transform().is_none());
    assert!(ColourSpace::Ocio("x".into()).transform().is_none());

    // sRGB 0.5 is 0.2140 linear (IEC 61966-2-1: ((0.5+0.055)/1.055)^2.4).
    let lin = ColourSpace::Linear.transform().unwrap();
    let out = lin.apply([0.5, 0.5, 0.5]);
    for v in out {
        assert!((v - 0.214_041).abs() < 1e-5, "linear: {v}");
    }
    // The same light through BT.709's OETF: 1.099·0.214041^0.45 − 0.099.
    let r709 = ColourSpace::Rec709.transform().unwrap();
    for v in r709.apply([0.5, 0.5, 0.5]) {
        assert!((v - 0.450_189).abs() < 1e-5, "rec709: {v}");
    }

    // White and black survive every space: the primaries matrices take
    // D65 white to D65 white by construction, which is the whole point of
    // the scaling step in `rgb_to_xyz`.
    for space in BUILT_IN_COLOUR_SPACES {
        let Some(t) = space.transform() else { continue };
        for v in t.apply([1.0, 1.0, 1.0]) {
            assert!((v - 1.0).abs() < 1e-6, "{} moved white", space.label());
        }
        for v in t.apply([0.0, 0.0, 0.0]) {
            assert!(v.abs() < 1e-9, "{} moved black", space.label());
        }
        let g = t.apply([0.5, 0.5, 0.5]);
        assert!(
            (g[0] - g[1]).abs() < 1e-9 && (g[1] - g[2]).abs() < 1e-9,
            "{} tinted a neutral: {g:?}",
            space.label()
        );
    }

    // Saturated Rec.709 red is inside Rec.2020's gamut, so it becomes a
    // *less* saturated 2020 triple — some green and blue appear, and the
    // red drops. (BT.2087's first column: 0.6274, 0.0691, 0.0164.)
    let r2020 = ColourSpace::Rec2020.transform().unwrap();
    let red = r2020.apply([1.0, 0.0, 0.0]);
    assert!(red[0] < 1.0 && red[0] > 0.75, "2020 red: {red:?}");
    assert!(red[1] > 0.0 && red[1] < red[0], "2020 red: {red:?}");
    assert!(red[2] > 0.0 && red[2] < red[1], "2020 red: {red:?}");

    // Display P3 is wider than 709 but narrower than 2020, so the same
    // red lands between the two.
    let p3 = ColourSpace::DisplayP3.transform().unwrap();
    let p3_red = p3.apply([1.0, 0.0, 0.0]);
    assert!(
        p3_red[0] > red[0],
        "P3 is narrower than 2020, so 709 red should stay redder in it: {p3_red:?} vs {red:?}"
    );
    assert!(p3_red[0] < 1.0, "P3 red: {p3_red:?}");

    assert_eq!(r2020.apply([0.3, 0.6, 0.9]), r2020.apply([0.3, 0.6, 0.9]));
}

#[test]
fn crop_maths_keeps_the_window_it_says_it_keeps() {
    let crop = Crop {
        top: 1,
        left: 2,
        bottom: 3,
        right: 4,
    };
    assert_eq!(crop.output_size(10, 10), (4, 6));
    assert_eq!(crop.window(10, 10), (2, 1, 4, 6));
    assert!(Crop::NONE.is_none());
    assert_eq!(Crop::NONE.output_size(10, 10), (10, 10));

    let silly = Crop {
        top: 99,
        left: 99,
        bottom: 99,
        right: 99,
    };
    assert_eq!(silly.output_size(10, 10), (1, 1));
    let (x, y, w, h) = silly.window(10, 10);
    assert_eq!((w, h), (1, 1));
    assert!(x < 10 && y < 10, "the window stays inside the frame");

    let frame: Vec<u8> = (0..12).collect();
    let one_off_each_side = Crop {
        top: 1,
        left: 1,
        bottom: 1,
        right: 1,
    };
    assert_eq!(one_off_each_side.apply(frame.clone(), 4, 3, 1), vec![5, 6]);
    let rgba: Vec<u8> = (0..(4 * 2 * 2)).collect();
    let right_half = Crop {
        top: 0,
        left: 1,
        bottom: 0,
        right: 0,
    };
    assert_eq!(
        right_half.apply(rgba, 2, 2, 4),
        vec![4, 5, 6, 7, 12, 13, 14, 15]
    );
    assert_eq!(Crop::NONE.apply(frame.clone(), 4, 3, 1), frame);
    assert_eq!(
        one_off_each_side.apply(vec![1, 2, 3], 4, 3, 1),
        vec![1, 2, 3]
    );
    // Regression: a zero-sized frame used to index past an empty buffer.
    assert!(one_off_each_side
        .apply::<u8>(Vec::new(), 0, 0, 4)
        .is_empty());
    assert!(one_off_each_side
        .apply::<u8>(Vec::new(), 4, 0, 4)
        .is_empty());
}

#[test]
fn the_pack_stage_writes_what_each_choice_asks_for() {
    let src = [100u8, 50, 0, 128, 10, 20, 30, 255];

    let rgb = pack_frame(&src, Channels::Rgb, AlphaMode::Premultiplied, None);
    assert_eq!(rgb, [100, 50, 0, 255, 10, 20, 30, 255]);

    let pre = pack_frame(&src, Channels::RgbAlpha, AlphaMode::Premultiplied, None);
    assert_eq!(pre, src);

    let straight = pack_frame(&src, Channels::RgbAlpha, AlphaMode::Straight, None);
    assert_eq!(straight[3], 128, "coverage itself is unchanged");
    assert_eq!(straight[0], 199, "100 / (128/255) rounds to 199");
    assert_eq!(straight[1], 100);
    assert_eq!(&straight[4..], &src[4..], "an opaque pixel is untouched");

    let odd = [200u8, 0, 0, 100, 9, 9, 9, 0];
    let straight = pack_frame(&odd, Channels::RgbAlpha, AlphaMode::Straight, None);
    assert_eq!(straight[0], 255);
    assert_eq!(&straight[4..], &[0, 0, 0, 0]);

    // Sixteen bits: the same rules on sixteen-bit input, written
    // little-endian and NOT widened from anything — the codes the deep
    // read-back gave are the codes the file gets.
    let deep = [40_000u16, 500, 0, 32_768, 1, 2, 3, 65_535];
    let wide = pack_frame(&deep, Channels::RgbAlpha, AlphaMode::Premultiplied, None);
    assert_eq!(wide.len(), deep.len() * 2);
    let samples: Vec<u16> = wide
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(samples, deep, "premultiplied sixteen-bit is a copy");

    let straight16 = pack_frame(&deep, Channels::RgbAlpha, AlphaMode::Straight, None);
    let first: Vec<u16> = straight16[..8]
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(first[0], 65_535, "40000 over half coverage clamps to full");
    assert_eq!(first[1], 1_000, "500 over half coverage doubles");
    assert_eq!(first[3], 32_768, "coverage itself is unchanged");
    // A sixteen-bit frame carries values eight bits cannot hold at all:
    // the odd codes here survive, where the old widened path could only
    // ever have written multiples of 257.
    assert!(
        samples.iter().any(|v| v % 257 != 0),
        "nothing here is a stretched byte"
    );
}

#[test]
fn the_bitrate_choice_resolves_auto_manual_and_neither() {
    use lumit_media::encode::ImageFormat;
    let auto = spec(ExportFormat::Video(VideoCodec::H264), 1920, 1080);
    assert_eq!(auto.bitrate, Bitrate::Auto, "auto is the default");
    assert_eq!(
        auto.resolved_bitrate((1920, 1080), 60.0),
        Some((16_000_000, Some(24_000_000)))
    );

    let manual = ExportSpec {
        bitrate: Bitrate::Manual {
            target_bps: 10_000_000,
            peak_bps: None,
        },
        ..auto.clone()
    };
    assert_eq!(
        manual.resolved_bitrate((1920, 1080), 60.0),
        Some((10_000_000, Some(15_000_000)))
    );

    let comp_sized = ExportSpec {
        target: None,
        ..auto.clone()
    };
    assert_eq!(
        comp_sized.resolved_bitrate((1280, 720), 30.0),
        Some((4_000_000, Some(6_000_000)))
    );

    let stills = ExportSpec {
        format: ExportFormat::Images(ImageFormat::Png),
        ..auto.clone()
    };
    assert_eq!(stills.resolved_bitrate((1920, 1080), 60.0), None);
    let sound = ExportSpec {
        format: ExportFormat::Audio(AudioFormat::M4a),
        ..auto
    };
    assert_eq!(sound.resolved_bitrate((1920, 1080), 60.0), None);
}

#[test]
fn render_overrides_clear_fx_and_solo_everywhere_or_nothing_at_all() {
    let (doc, comp_id) = solid_doc(32, 16);
    let mut seeded = Document::clone(&doc);
    for item in &mut seeded.items {
        if let ProjectItem::Composition(c) = item {
            let c = Arc::make_mut(c);
            for l in &mut c.layers {
                l.switches.fx = true;
                l.switches.solo = true;
            }
        }
    }
    let seeded = Arc::new(seeded);

    assert!(apply_render_overrides(&seeded, &RenderOptions::default()).is_none());

    let off = RenderOptions {
        effects: false,
        honour_solo: false,
        ..RenderOptions::default()
    };
    let patched = apply_render_overrides(&seeded, &off).expect("something changed");
    let layer = &patched.comp(comp_id).unwrap().layers[0];
    assert!(!layer.switches.fx, "effects off clears the fx switch");
    assert!(!layer.switches.solo, "solo ignored clears the solo switch");
    let original = &seeded.comp(comp_id).unwrap().layers[0];
    assert!(original.switches.fx && original.switches.solo);

    let fx_only = RenderOptions {
        effects: false,
        ..RenderOptions::default()
    };
    let patched = apply_render_overrides(&seeded, &fx_only).unwrap();
    let layer = &patched.comp(comp_id).unwrap().layers[0];
    assert!(!layer.switches.fx && layer.switches.solo);
}

fn nested_guide_doc() -> (Arc<Document>, Uuid, Uuid, Uuid) {
    use lumit_core::model::{Composition, LayerKind, LinearColour};
    use lumit_core::time::{Duration as CompDuration, FrameRate, Rational};
    let (doc, inner_id) = solid_doc(32, 16);
    let mut doc = Document::clone(&doc);

    // The nested comp gains a guide layer above its solid.
    let inner_guide = Uuid::now_v7();
    // Half-opaque, so a guide layer over the whole frame does not occlude
    // what is under it — the occlusion cull would hide the nested comp
    // from the draw list and the test would prove nothing.
    let mut template = doc.comp(inner_id).unwrap().layers[0].clone();
    template.transform.opacity = lumit_core::anim::Property::fixed(50.0);
    let template = template;
    if let Some(c) = doc.comp_mut(inner_id) {
        let mut g = template.clone();
        g.id = inner_guide;
        g.name = "Inner guide".into();
        g.switches.guide = true;
        c.layers.insert(0, g);
    }

    let outer_guide = Uuid::now_v7();
    let mut precomp = template.clone();
    precomp.transform.opacity = lumit_core::anim::Property::fixed(100.0);
    precomp.id = Uuid::now_v7();
    precomp.name = "Nested".into();
    precomp.kind = LayerKind::Precomp { comp: inner_id };
    let mut guide = template.clone();
    guide.id = outer_guide;
    guide.name = "Outer guide".into();
    guide.switches.guide = true;
    let outer_id = Uuid::now_v7();
    let comp = Composition {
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
        id: outer_id,
        name: "Outer".into(),
        width: 32,
        height: 16,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: CompDuration(Rational::new(5, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![guide, precomp],
        markers: Vec::new(),
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), outer_id, outer_guide, inner_guide)
}

fn nested_comp_of(doc: &Arc<Document>, outer: Uuid) -> Uuid {
    doc.comp(outer)
        .unwrap()
        .layers
        .iter()
        .find_map(|l| match l.kind {
            lumit_core::model::LayerKind::Precomp { comp } => Some(comp),
            _ => None,
        })
        .unwrap()
}

/// A two-level document for the motion-blur override: an outer comp
/// holding a Precomp of [`solid_doc`]'s comp, both comp masters off, and
/// the solid inside the nested comp **checked** for blur. Moving, so the
/// sub-frame samples are genuinely different placements rather than the
/// same one sixteen times. Answers the outer comp id and the nested one.
fn checked_blur_doc() -> (Arc<Document>, Uuid, Uuid) {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::model::{Composition, LayerKind, LinearColour};
    use lumit_core::time::{Duration as CompDuration, FrameRate, Rational};
    let (doc, inner_id) = solid_doc(32, 16);
    let mut doc = Document::clone(&doc);

    let mut template = doc.comp(inner_id).unwrap().layers[0].clone();
    for item in &mut doc.items {
        if let ProjectItem::Composition(c) = item {
            if c.id == inner_id {
                let c = Arc::make_mut(c);
                for l in &mut c.layers {
                    l.switches.motion_blur = true;
                    // A layer standing still smears into itself, which no
                    // test could tell from not smearing at all.
                    let key = |t: i64, value: f64| Keyframe {
                        time: Rational::new(t, 1).unwrap(),
                        value,
                        interp_in: SideInterp::Linear,
                        interp_out: SideInterp::Linear,
                    };
                    l.transform.position_x = Property {
                        animation: Animation::Keyframed(vec![key(0, 0.0), key(5, 400.0)]),
                        extra: serde_json::Map::new(),
                    };
                }
                template = c.layers[0].clone();
            }
        }
    }

    let mut precomp = template.clone();
    precomp.id = Uuid::now_v7();
    precomp.name = "Nested".into();
    precomp.kind = LayerKind::Precomp { comp: inner_id };
    let outer_id = Uuid::now_v7();
    let comp = Composition {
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
        id: outer_id,
        name: "Outer".into(),
        width: 32,
        height: 16,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: CompDuration(Rational::new(5, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![precomp],
        markers: Vec::new(),
        // Off, like the nested one: the point of *On for checked layers*
        // is that it reaches a master that is off at every depth.
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), outer_id, inner_id)
}

/// The blur the one shared helper works out for a comp and a
/// layer: what the preview draws and what the export draws, from the same
/// call, so this test reads the picture rather than the switches.
fn blur_samples(doc: &Document, comp_id: Uuid) -> usize {
    let comp = doc.comp(comp_id).unwrap();
    let context = Arc::new(lumit_core::expression::ExpressionContext::detached());
    crate::build::motion_blur::copies(comp, &comp.layers[0], 0.5, context)
}

#[test]
fn the_motion_blur_override_reaches_every_comp_in_the_walk() {
    let (doc, outer_id, inner_id) = checked_blur_doc();

    assert!(
        apply_render_overrides(&doc, &RenderOptions::default()).is_none(),
        "the comp's own setting is passthrough, so nothing is copied"
    );
    assert_eq!(blur_samples(&doc, inner_id), 0);

    let on = RenderOptions {
        motion_blur: MotionBlurOverride::OnForChecked,
        ..RenderOptions::default()
    };
    let delivery = apply_render_overrides(&doc, &on).expect("the masters change");
    for comp in [outer_id, inner_id] {
        assert!(
            delivery.comp(comp).unwrap().motion_blur.enabled,
            "the master goes on in every comp, nested ones included"
        );
    }
    assert!(
        delivery.comp(inner_id).unwrap().layers[0]
            .switches
            .motion_blur,
        "the per-layer checks are what the phrase honours, so they stand"
    );
    assert_eq!(blur_samples(&delivery, inner_id), 16);
    assert!(!doc.comp(inner_id).unwrap().motion_blur.enabled);

    let mut seeded = Document::clone(&delivery);
    for item in &mut seeded.items {
        if let ProjectItem::Composition(c) = item {
            Arc::make_mut(c).motion_blur.enabled = true;
        }
    }
    let seeded = Arc::new(seeded);
    assert_eq!(blur_samples(&seeded, inner_id), 16);
    let off = RenderOptions {
        motion_blur: MotionBlurOverride::OffForAll,
        ..RenderOptions::default()
    };
    let delivery = apply_render_overrides(&seeded, &off).expect("the masters change back");
    for comp in [outer_id, inner_id] {
        assert!(!delivery.comp(comp).unwrap().motion_blur.enabled);
    }
    assert!(
        !delivery.comp(inner_id).unwrap().layers[0]
            .switches
            .motion_blur,
        "*for all layers* clears the checks too, not just the one gate"
    );
    assert_eq!(blur_samples(&delivery, inner_id), 0);
}

/// A comp whose one footage layer blends between source frames: 24fps
/// media in a 30fps comp, so the moment asked for lands between two frames
/// the file has. Answers the document, the comp and the probes.
fn blending_footage_doc() -> (
    Arc<Document>,
    Uuid,
    std::collections::HashMap<Uuid, crate::source::SourceProbe>,
) {
    use lumit_core::model::{
        Composition, FootageItem, LayerKind, LinearColour, MediaRef, Switches,
    };
    use lumit_core::time::{Duration as CompDuration, FrameRate, Rational};
    let mut doc = Document::new();
    let item = Uuid::now_v7();
    doc.items.push(ProjectItem::Footage(FootageItem {
        sequence: None,
        id: item,
        name: "shot.mp4".into(),
        media: MediaRef {
            relative_path: "shot.mp4".into(),
            absolute_path: "shot.mp4".into(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        extra: serde_json::Map::new(),
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    }));
    let (solid, comp_id) = solid_doc(32, 16);
    let mut layer = solid.comp(comp_id).unwrap().layers[0].clone();
    layer.kind = LayerKind::Footage { item };
    layer.interpolation = Interpolation::Blend;
    layer.switches = Switches::default();
    let comp_id = Uuid::now_v7();
    let comp = Composition {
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
        id: comp_id,
        name: "Scene".into(),
        width: 32,
        height: 16,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: CompDuration(Rational::new(5, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![layer],
        markers: Vec::new(),
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    let mut probes = std::collections::HashMap::new();
    probes.insert(
        item,
        crate::source::SourceProbe::Video {
            fps: 24.0,
            width: 32,
            height: 16,
            frames: 120,
            audio: false,
        },
    );
    (Arc::new(doc), comp_id, probes)
}

fn plan_blends(doc: &Document, comp_id: Uuid, probes: &dyn crate::source::SourceProbes) -> bool {
    let comp = doc.comp(comp_id).unwrap();
    crate::plan::plan_comp_frame(doc, comp, 0.05, crate::plan::Quality::default(), probes)
        .iter()
        .any(|job| job.blend.is_some())
}

#[test]
fn the_retime_blend_override_stops_the_blend_and_the_default_never_copies() {
    let (doc, comp_id, probes) = blending_footage_doc();

    assert!(
        apply_render_overrides(&doc, &RenderOptions::default()).is_none(),
        "current settings is passthrough, so nothing is copied"
    );
    assert!(
        plan_blends(&doc, comp_id, &probes),
        "the scenario has to blend before the override can stop it"
    );

    let off = RenderOptions {
        retime_blend: RetimeBlendOverride::OffForAll,
        ..RenderOptions::default()
    };
    let delivery = apply_render_overrides(&doc, &off).expect("the policy changes");
    assert_eq!(
        delivery.comp(comp_id).unwrap().layers[0].interpolation,
        Interpolation::Nearest
    );
    assert!(
        !plan_blends(&delivery, comp_id, &probes),
        "off for all layers asks the decoder for whole source frames"
    );
    assert_eq!(
        doc.comp(comp_id).unwrap().layers[0].interpolation,
        Interpolation::Blend
    );
}

mod alpha;
mod crop;
mod default_tags;
mod spec_check;
mod viewer_projection;
