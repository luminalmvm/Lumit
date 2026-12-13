use super::*;
use lumit_core::retime::Interpolation;

#[test]
fn render_overrides_clear_fx_and_solo_everywhere_or_nothing_at_all() {
    let (doc, comp_id) = solid_doc(32, 16);
    let mut seeded = Document::clone(&doc);
    for item in &mut seeded.items {
        if let ProjectItem::Composition(c) = item {
            let c = std::sync::Arc::make_mut(c);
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
    for item in &mut doc.items {
        if let ProjectItem::Composition(c) = item {
            if c.id == inner_id {
                let mut g = template.clone();
                g.id = inner_guide;
                g.name = "Inner guide".into();
                g.switches.guide = true;
                let c = std::sync::Arc::make_mut(c);
                c.layers.insert(0, g);
            }
        }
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
    doc.items.push(ProjectItem::Composition(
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
        }
        .into(),
    ));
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
                let c = std::sync::Arc::make_mut(c);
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
    doc.items.push(ProjectItem::Composition(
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
        }
        .into(),
    ));
    (Arc::new(doc), outer_id, inner_id)
}

/// The blur the one shared helper works out for a comp and a
/// layer: what the preview draws and what the export draws, from the same
/// call, so this test reads the picture rather than the switches.
fn blur_samples(doc: &Document, comp_id: Uuid) -> usize {
    let comp = doc.comp(comp_id).unwrap();
    let context = Arc::new(lumit_core::expression::ExpressionContext::detached());
    crate::build::motion_blur::samples(comp, &comp.layers[0], 0.5, (10.0, 10.0), context).len()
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
            let c = std::sync::Arc::make_mut(c);
            c.motion_blur.enabled = true;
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
    doc.items.push(ProjectItem::Composition(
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
        }
        .into(),
    ));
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

#[test]
fn an_export_draws_the_focus_zebra_only_when_it_is_on() {
    let (doc, comp_id) = solid_doc(32, 16);
    let with_dof = |zebra: bool| {
        let mut copy = Document::clone(&doc);
        for item in &mut copy.items {
            if let ProjectItem::Composition(c) = item {
                // Its own picture as the depth, so the whole layer is in
                // focus and the stripes, when on, cover it.
                let id = c.layers[0].id;
                let mut dof = lumit_core::fx::builtins::instantiate("dof").unwrap();
                for p in &mut dof.params {
                    match p.id.as_str() {
                        "zebra" => p.value = lumit_core::model::EffectValue::Bool(zebra),
                        "depth" => p.value = lumit_core::model::EffectValue::Layer(Some(id)),
                        _ => {}
                    }
                }
                let c = std::sync::Arc::make_mut(c);
                c.layers[0].effects.push(dof);
            }
        }
        Arc::new(copy)
    };
    let dir = tempfile::tempdir().unwrap();
    let mut sp = spec(
        ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
        32,
        16,
    );
    sp.range = Some((0, 1));
    let export = |doc: &Arc<Document>, name: &str| {
        let out = dir.path().join(name);
        run_now(doc, comp_id, &out, &sp)?.expect("the export runs");
        Some(std::fs::read(lumit_media::encode::sequence_frame_path(&out, 1)).unwrap())
    };
    let Some(plain) = export(&doc, "plain.png") else {
        return;
    };
    let off = export(&with_dof(false), "off.png").unwrap();
    let on = export(&with_dof(true), "on.png").unwrap();
    assert_eq!(off, plain, "no Zebra, no stripes");
    assert_ne!(on, plain, "the stripes are in the file");
}

#[test]
fn an_export_writes_the_same_file_as_if_the_guide_layers_were_not_there() {
    let (with_guides, outer_id, outer_guide, inner_guide) = nested_guide_doc();
    let inner_id = nested_comp_of(&with_guides, outer_id);
    let mut without = Document::clone(&with_guides);
    for item in &mut without.items {
        if let ProjectItem::Composition(c) = item {
            let c = std::sync::Arc::make_mut(c);
            c.layers
                .retain(|l| l.id != outer_guide && l.id != inner_guide);
        }
    }
    assert_eq!(without.comp(inner_id).unwrap().layers.len(), 1);
    let without = Arc::new(without);

    let dir = tempfile::tempdir().unwrap();
    let mut sp = spec(
        ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
        32,
        16,
    );
    sp.range = Some((0, 1));
    let one = dir.path().join("with.png");
    let two = dir.path().join("without.png");
    let Some(first) = run_now(&with_guides, outer_id, &one, &sp) else {
        return;
    };
    first.expect("the guide export runs");
    run_now(&without, outer_id, &two, &sp)
        .expect("an adapter was there a moment ago")
        .expect("the plain export runs");

    let read = |p: &std::path::Path| {
        std::fs::read(lumit_media::encode::sequence_frame_path(p, 1)).unwrap()
    };
    assert_eq!(
        read(&one),
        read(&two),
        "a guide layer changes nothing about the delivered file"
    );
}
