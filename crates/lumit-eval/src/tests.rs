use super::*;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::model::{
    Composition, Document, Layer, LayerKind, LinearColour, ProjectItem, SolidDef, Switches,
    TextDocument, TransformGroup,
};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};

mod graph_host;
mod graph_time;
mod temporal_precomp;

struct StubStamper;
impl SourceStamper for StubStamper {
    fn stamp(&self, item: Uuid, lt: f64, _native: bool) -> Option<(String, u64)> {
        Some((format!("stub:{item}"), (lt * 60.0).round().max(0.0) as u64))
    }
}

struct UnknownStamper;
impl SourceStamper for UnknownStamper {
    fn stamp(&self, _item: Uuid, _lt: f64, _native: bool) -> Option<(String, u64)> {
        None
    }
}

fn secs(s: f64) -> CompTime {
    CompTime(Rational::from_f64_on_grid(s, Rational::FLICK_DEN).unwrap())
}

fn linear_retime(points: &[(f64, f64)]) -> lumit_core::anim::Property {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    Property {
        animation: Animation::Keyframed(
            points
                .iter()
                .map(|&(t, s)| Keyframe {
                    time: Rational::from_f64_on_grid(t, Rational::FLICK_DEN).unwrap(),
                    value: s,
                    interp_in: SideInterp::Linear,
                    interp_out: SideInterp::Linear,
                })
                .collect(),
        ),
        extra: serde_json::Map::new(),
    }
}

fn text_layer(text: &str, in_s: f64, out_s: f64, offset_s: f64) -> Layer {
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "t".into(),
        kind: LayerKind::Text {
            document: TextDocument {
                text: text.into(),
                expression: None,
                keys: None,
                number: None,
                size: 72.0,
                fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
                path: None,
                path_offset: lumit_core::anim::Property::zero(),
                animators: Vec::new(),
                style: Default::default(),
                paragraph: Default::default(),
                captions: None,
                extra: serde_json::Map::new(),
            },
        },
        in_point: secs(in_s),
        out_point: secs(out_s),
        start_offset: secs(offset_s),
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
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

fn comp_with(layers: Vec<Layer>) -> Composition {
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
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::new(60, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: LinearColour([0.0, 0.0, 0.0, 1.0]),
        work_area: None,
        layers,
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    }
}

fn key(doc: &Document, comp: &Composition, t: f64) -> FrameKey {
    comp_frame_key(
        &Arc::new(doc.clone()),
        comp,
        t,
        Quality::default(),
        &StubStamper,
    )
    .unwrap()
}

mod edits;
mod effects;

#[test]
fn expression_driven_text_keys_per_frame() {
    let doc = Document::new();
    let mut l = text_layer("ignored", 0.0, 10.0, 0.0);
    if let LayerKind::Text { document } = &mut l.kind {
        document.expression = Some("time".into());
    }
    let comp = comp_with(vec![l]);
    assert_ne!(key(&doc, &comp, 1.0), key(&doc, &comp, 2.0));
}

#[test]
fn a_text_layer_keys_by_its_style_and_its_paragraph() {
    let doc = Document::new();
    let styled = |edit: &dyn Fn(&mut lumit_core::model::TextDocument)| {
        let mut l = text_layer("Lumit", 0.0, 10.0, 0.0);
        if let LayerKind::Text { document } = &mut l.kind {
            edit(document);
        }
        key(&doc, &comp_with(vec![l]), 1.0)
    };
    let plain = styled(&|_| {});
    let tracked = styled(&|d| d.style.tracking = 50.0);
    let bold = styled(&|d| d.style.face = "Bold".into());
    let centred = styled(&|d| d.paragraph.align = lumit_core::text::TextAlign::Centre);
    assert_ne!(plain, tracked, "tracking left the name alone");
    assert_ne!(tracked, bold);
    assert_ne!(plain, centred, "alignment left the name alone");
    assert_eq!(plain, styled(&|d| d.style.scale_x = 100.0));
    let offset = |by: f64| {
        styled(&move |d| {
            let mut a = lumit_core::text::TextAnimator::new("A");
            a.character_offset = lumit_core::anim::Property::fixed(by);
            d.animators = vec![a];
        })
    };
    assert_ne!(
        offset(1.0),
        offset(2.0),
        "character offset left the name alone"
    );
}

#[test]
fn soloing_an_audio_layer_does_not_blank_the_picture() {
    let doc = Document::new();
    let mut audio = text_layer("", 0.0, 10.0, 0.0);
    audio.kind = LayerKind::Footage {
        item: Uuid::now_v7(),
    };
    audio.audio_only = true;
    let picture = text_layer("hello", 0.0, 10.0, 0.0);

    let quiet = comp_with(vec![picture.clone(), audio.clone()]);
    audio.switches.solo = true;
    let soloed = comp_with(vec![picture, audio]);

    assert_eq!(
        key(&doc, &soloed, 1.0),
        key(&doc, &quiet, 1.0),
        "the picture is the same picture, so it keeps its name"
    );
}

#[test]
fn a_frame_is_renamed_when_later_casters_change_its_shadow_size() {
    let doc = Document::new();
    let with = |later: usize| {
        let early = (0..12).map(|_| text_layer("card", 0.0, 6.0, 0.0));
        let later = (0..later).map(|_| text_layer("card", 5.0, 9.0, 0.0));
        let mut layers: Vec<Layer> = early.chain(later).collect();
        for l in &mut layers {
            l.switches.three_d = true;
            l.transform.material.casts_shadows = lumit_core::model::ShadowMode::On;
        }
        key(&doc, &comp_with(layers), 1.0)
    };
    assert_eq!(with(0), with(4));
    assert_ne!(with(4), with(5));
    assert_eq!(with(5), with(20));
}

#[test]
fn a_layer_that_joins_two_shots_renames_the_frames_of_both() {
    use lumit_core::model::{ProjectItem, ShadowMode, SolidDef};
    let mut doc = Document::new();
    let card = Uuid::from_u128(1);
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: card,
        name: "Card".into(),
        colour: LinearColour([0.3, 0.3, 0.3, 1.0]),
        width: 100,
        height: 100,
        extra: serde_json::Map::new(),
    }));
    let casting = |kind: Option<LayerKind>, from: f64, to: f64| {
        let mut l = text_layer("title", from, to, 0.0);
        l.kind = kind.unwrap_or(l.kind);
        l.switches.three_d = true;
        l.transform.material.casts_shadows = ShadowMode::On;
        l
    };
    let small = || Some(LayerKind::Solid { def: card });
    let names = |joins: Option<Layer>| {
        let titles = (0..17).map(|_| casting(None, 0.0, 4.0));
        let crowd = (0..400).map(|_| casting(small(), 4.0, 9.0));
        let comp = comp_with(joins.into_iter().chain(titles).chain(crowd).collect());
        [1.0, 8.0].map(|t| key(&doc, &comp, t))
    };
    let joining = casting(small(), 3.0, 5.0);
    let (apart, joined) = (names(None), names(Some(joining.clone())));
    assert_ne!(apart[0], joined[0]);
    assert_ne!(apart[1], joined[1]);
    let mut hidden = joining;
    hidden.switches.visible = false;
    let (trimmed, moved) = (casting(small(), 3.0, 4.0), casting(small(), 5.0, 7.0));
    for layer in [hidden, trimmed, moved] {
        assert_eq!(names(Some(layer)), apart);
    }
}

#[test]
fn an_earlier_moment_is_named_by_its_own_shadow_size() {
    use lumit_core::model::{LightDef, ProjectItem, ShadowMode, SolidDef};
    let mut doc = Document::new();
    let card = Uuid::from_u128(1);
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: card,
        name: "Card".into(),
        colour: LinearColour([0.3, 0.3, 0.3, 1.0]),
        width: 100,
        height: 100,
        extra: serde_json::Map::new(),
    }));
    let casting = |to: f64| {
        let mut l = text_layer("title", 0.0, to, 0.0);
        l.switches.three_d = true;
        l.transform.material.casts_shadows = ShadowMode::On;
        l
    };
    let small = |to: f64| {
        let mut l = casting(to);
        l.kind = LayerKind::Solid { def: card };
        l
    };
    let mut light = text_layer("light", 0.0, 10.0, 0.0);
    light.kind = LayerKind::Light {
        light: Box::new(LightDef::default()),
    };
    let cards = (0..17).map(|_| small(10.0));
    let inner = comp_with(cards.chain([light]).collect());
    let mut held = text_layer("held", 0.0, 5.0, 0.0);
    held.kind = LayerKind::Precomp { comp: inner.id };
    held.switches.collapse = true;
    doc.items.push(ProjectItem::Composition(inner.into()));
    let mut echo = text_layer("echo", 0.0, 10.0, 0.0);
    echo.adjustment = true;
    let effect = lumit_core::fx::builtins::instantiate("echo").unwrap();
    echo.effects.push(effect);
    let name = |early: Option<Layer>| {
        let layers = [echo.clone(), held.clone()].into_iter().chain(early);
        key(&doc, &comp_with(layers.collect()), 5.0)
    };
    assert_eq!(name(None), name(Some(small(1.0))));
    assert_ne!(name(None), name(Some(casting(1.0))));
}

#[test]
fn unknown_footage_makes_the_frame_unkeyable() {
    let doc = Document::new();
    let mut l = text_layer("", 0.0, 5.0, 0.0);
    l.kind = LayerKind::Footage {
        item: Uuid::now_v7(),
    };
    let comp = comp_with(vec![l]);
    assert!(comp_frame_key(
        &Arc::new(doc.clone()),
        &comp,
        1.0,
        Quality::default(),
        &UnknownStamper
    )
    .is_none());
    assert!(comp_frame_key(
        &Arc::new(doc.clone()),
        &comp,
        1.0,
        Quality::default(),
        &StubStamper
    )
    .is_some());
}

#[test]
fn retime_keys_the_source_frame_not_the_local_frame() {
    let doc = Document::new();
    let item = Uuid::now_v7();
    let footage = |retime| {
        let mut l = text_layer("", 0.0, 10.0, 0.0);
        l.kind = LayerKind::Footage { item };
        l.retime = retime;
        comp_with(vec![l])
    };
    let plain = footage(None);
    let half = footage(Some(linear_retime(&[(0.0, 0.0), (10.0, 5.0)])));
    let k = |c: &Composition, t| {
        comp_frame_key(
            &Arc::new(doc.clone()),
            c,
            t,
            Quality::default(),
            &StubStamper,
        )
        .unwrap()
    };
    assert_eq!(k(&half, 2.0), k(&plain, 1.0));
    assert_ne!(k(&half, 2.0), k(&plain, 2.0));
}

#[test]
fn an_effect_that_reads_the_frame_before_names_it() {
    let doc = Document::new();
    let item = Uuid::now_v7();
    let held = |enabled: bool| {
        let mut l = text_layer("", 0.0, 10.0, 0.0);
        let mut datamosh = lumit_core::fx::builtins::instantiate("datamosh").unwrap();
        datamosh.enabled = enabled;
        l.effects.push(datamosh);
        l.kind = LayerKind::Footage { item };
        l.retime = Some(linear_retime(&[(0.0, 0.0), (1.0, 1.0), (3.0, 1.0)]));
        comp_with(vec![l])
    };
    let (on, off) = (held(true), held(false));
    assert_eq!(key(&doc, &off, 1.0), key(&doc, &off, 2.0), "one held frame");
    assert_ne!(
        key(&doc, &on, 1.0),
        key(&doc, &on, 2.0),
        "a new frame before"
    );
}

#[test]
fn interpolation_policy_keys_only_when_it_synthesises() {
    use lumit_core::retime::{FlowParams, Interpolation};
    let doc = Document::new();
    let item = Uuid::now_v7();
    let footage = |interp: Interpolation| {
        let mut l = text_layer("", 0.0, 10.0, 0.0);
        l.kind = LayerKind::Footage { item };
        l.interpolation = interp;
        comp_with(vec![l])
    };
    let k = |c: &Composition| {
        comp_frame_key(
            &Arc::new(doc.clone()),
            c,
            1.0,
            Quality::default(),
            &StubStamper,
        )
        .unwrap()
    };
    let plain = k(&footage(Interpolation::Nearest));
    let blend = k(&footage(Interpolation::Blend));
    assert_ne!(plain, blend);
    let native = k(&footage(Interpolation::Flow(FlowParams::default())));
    let half = k(&footage(Interpolation::Flow(FlowParams {
        resolution: lumit_core::retime::FlowResolution::Half,
        ..FlowParams::default()
    })));
    assert_ne!(blend, native);
    assert_ne!(native, half);
    let knobs = [
        FlowParams {
            detail: lumit_core::retime::VectorDetail::Ultra,
            ..FlowParams::default()
        },
        FlowParams {
            smoothness: 90.0,
            ..FlowParams::default()
        },
        FlowParams {
            occlusion: lumit_core::retime::OcclusionMode::Blend,
            ..FlowParams::default()
        },
        FlowParams {
            fallback: lumit_core::retime::FlowFallback::Nearest,
            ..FlowParams::default()
        },
        FlowParams {
            hud_guard: false,
            ..FlowParams::default()
        },
        FlowParams {
            engine: lumit_core::retime::FlowEngineChoice::Rife,
            ..FlowParams::default()
        },
    ];
    for p in knobs {
        assert_ne!(
            native,
            k(&footage(Interpolation::Flow(p.clone()))),
            "a flow parameter that changes the picture must change the key: {p:?}"
        );
    }
}

#[test]
fn synthesising_interpolation_keys_each_sub_frame_position() {
    use lumit_core::retime::{FlowParams, Interpolation};
    let doc = Document::new();
    let item = Uuid::now_v7();
    let footage = |interp: Interpolation| {
        let mut l = text_layer("", 0.0, 10.0, 0.0);
        l.kind = LayerKind::Footage { item };
        l.interpolation = interp;
        comp_with(vec![l])
    };
    let key = |c: &Composition, t: f64| {
        comp_frame_key(
            &Arc::new(doc.clone()),
            c,
            t,
            Quality::default(),
            &StubStamper,
        )
        .unwrap()
    };
    assert_eq!(
        StubStamper.stamp(item, 1.000, false).unwrap().1,
        StubStamper.stamp(item, 1.004, false).unwrap().1,
    );
    for policy in [
        Interpolation::Blend,
        Interpolation::Flow(FlowParams::default()),
    ] {
        let c = footage(policy);
        assert_ne!(
            key(&c, 1.000),
            key(&c, 1.004),
            "a synthesising policy must key each sub-frame position distinctly"
        );
    }
    let nearest = footage(Interpolation::Nearest);
    assert_eq!(
        key(&nearest, 1.000),
        key(&nearest, 1.004),
        "Nearest shows the one stamped frame — its keys stay shared"
    );
}

#[test]
fn per_layer_motion_blur_feeds_the_key() {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    use lumit_core::model::MotionBlur;
    let doc = Document::new();
    let kf = |t: i64, v: f64| Keyframe {
        time: Rational::new(t, 1).unwrap(),
        value: v,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let triangle = || {
        let mut l = text_layer("m", 0.0, 10.0, 0.0);
        l.transform.position_x = Property {
            extra: serde_json::Map::new(),
            animation: Animation::Keyframed(vec![kf(0, 0.0), kf(2, 400.0), kf(4, 0.0)]),
        };
        l
    };
    let off = comp_with(vec![triangle()]);
    let mut switch_only = off.clone();
    switch_only.layers[0].switches.motion_blur = true;
    assert_eq!(key(&doc, &off, 1.0), key(&doc, &switch_only, 1.0));
    assert_eq!(key(&doc, &off, 1.0), key(&doc, &off, 3.0));

    let on = || {
        let mut c = off.clone();
        c.motion_blur = MotionBlur {
            enabled: true,
            ..MotionBlur::default()
        };
        c.layers[0].switches.motion_blur = true;
        c
    };
    let blurred = on();
    let at1 = key(&doc, &blurred, 1.0);
    assert_ne!(key(&doc, &off, 1.0), at1);
    let mut master_only = blurred.clone();
    master_only.layers[0].switches.motion_blur = false;
    assert_ne!(at1, key(&doc, &master_only, 1.0));
    assert_ne!(at1, key(&doc, &blurred, 3.0));

    for tweak in [
        |m: &mut MotionBlur| m.shutter_angle = 90.0,
        |m: &mut MotionBlur| m.shutter_phase = 0.0,
        |m: &mut MotionBlur| m.samples = 8,
    ] {
        let mut c = blurred.clone();
        tweak(&mut c.motion_blur);
        assert_ne!(at1, key(&doc, &c, 1.0));
    }

    let mut doc = Document::new();
    let inner_id = off.id;
    doc.items.push(ProjectItem::Composition(off.into()));
    let mut placed = precomp_layer(inner_id);
    placed.transform.position_x = triangle().transform.position_x;
    placed.switches.collapse = true;
    placed.switches.motion_blur = true;
    let mut shot = comp_with(vec![placed]);
    shot.motion_blur.enabled = true;
    let sharp = key(&doc, &shot, 1.0);
    doc.comp_mut(inner_id).unwrap().layers[0]
        .switches
        .motion_blur = true;
    assert_ne!(sharp, key(&doc, &shot, 1.0));
}

#[test]
fn sequence_keys_the_active_clip() {
    use lumit_core::sequence::{Clip, ClipSource};
    use lumit_core::time::Rational;
    let doc = Document::new();
    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    let r = |n| Rational::new(n, 1).unwrap();
    let clips = vec![
        Clip::new(ClipSource::Footage(a), r(0), r(2), r(0), r(2)),
        Clip::new(ClipSource::Footage(b), r(0), r(2), r(3), r(2)),
    ];
    let mut l = text_layer("", 0.0, 10.0, 0.0);
    l.kind = LayerKind::Sequence {
        clips: clips.into(),
    };
    let comp = comp_with(vec![l]);
    let k = |t| {
        comp_frame_key(
            &Arc::new(doc.clone()),
            &comp,
            t,
            Quality::default(),
            &StubStamper,
        )
    };
    assert!(k(1.0).is_some() && k(4.0).is_some() && k(2.5).is_some());
    assert_ne!(k(1.0), k(4.0));
    assert_ne!(k(1.0), k(2.5));
}

#[test]
fn a_composition_clip_is_named_by_what_its_composition_holds() {
    use lumit_core::sequence::{Clip, ClipSource};
    let r = |n| Rational::new(n, 1).unwrap();
    let scene = |words: &str| {
        let mut held = text_layer(words, 0.0, 10.0, 0.0);
        held.id = Uuid::from_u128(1);
        let mut inner = comp_with(vec![held]);
        inner.id = Uuid::from_u128(2);
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Composition(inner.into()));
        let mut row = text_layer("", 0.0, 10.0, 0.0);
        row.id = Uuid::from_u128(3);
        let plays = ClipSource::Comp(Uuid::from_u128(2));
        row.kind = LayerKind::Sequence {
            clips: vec![Clip::new(plays, r(0), r(4), r(0), r(4))].into(),
        };
        let mut outer = comp_with(vec![row]);
        outer.id = Uuid::from_u128(4);
        key(&doc, &outer, 1.0)
    };
    assert_eq!(scene("one"), scene("one"));
    assert_ne!(scene("one"), scene("two"), "an edit inside the comp");
}

#[test]
fn a_mixed_sequence_moment_is_named_for_all_it_shows() {
    use lumit_core::sequence::{Clip, ClipSource, Fade, FadeShape};
    let doc = Document::new();
    let r = |n| Rational::new(n, 1).unwrap();
    let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let row = |clips: Vec<Clip>| {
        let mut l = text_layer("", 0.0, 10.0, 0.0);
        l.id = Uuid::from_u128(3);
        l.kind = LayerKind::Sequence {
            clips: clips.into(),
        };
        let mut comp = comp_with(vec![l]);
        comp.id = Uuid::from_u128(4);
        comp
    };
    let clip_a = Clip::new(ClipSource::Footage(a), r(0), r(3), r(0), r(3));
    let clip_b = Clip::new(ClipSource::Footage(b), r(0), r(3), r(2), r(3));
    let cut = row(vec![clip_a.clone(), clip_b.clone()]);
    let dissolving = key(&doc, &cut, 2.5);
    let mut linear = clip_b.clone();
    linear.fade_in.shape = FadeShape::Linear;
    let reshaped = row(vec![clip_a.clone(), linear]);
    assert_ne!(dissolving, key(&doc, &reshaped, 2.5), "the gain");
    let mut other = clip_a.clone();
    other.source = ClipSource::Footage(Uuid::from_u128(5));
    let swapped = row(vec![other, clip_b.clone()]);
    assert_ne!(dissolving, key(&doc, &swapped, 2.5), "the clip under");

    let mut faded = clip_a.clone();
    faded.fade_in = Fade {
        seconds: r(1),
        shape: FadeShape::Linear,
    };
    let fading = row(vec![faded, clip_b]);
    assert_ne!(key(&doc, &fading, 0.25), key(&doc, &cut, 0.25));
    assert_eq!(key(&doc, &fading, 1.0), key(&doc, &cut, 1.0));
}

#[test]
fn a_clip_is_named_at_the_size_its_layer_is_decoded_at() {
    use lumit_core::sequence::{Clip, ClipSource};
    struct Shown;
    impl SourceStamper for Shown {
        fn stamp(&self, item: Uuid, lt: f64, native: bool) -> Option<(String, u64)> {
            StubStamper.stamp(item, lt, native)
        }
        fn stamp_layer(&self, _: Uuid, _: f64, _: bool, _: &Layer) -> Option<(String, u64)> {
            Some(("small".to_owned(), 0))
        }
    }
    let r = |n| Rational::new(n, 1).unwrap();
    let item = ClipSource::Footage(Uuid::from_u128(1));
    let mut row = text_layer("", 0.0, 10.0, 0.0);
    row.kind = LayerKind::Sequence {
        clips: vec![Clip::new(item, r(0), r(3), r(0), r(3))].into(),
    };
    let comp = comp_with(vec![row]);
    let doc = Document::new();
    let small = comp_frame_key(
        &Arc::new(doc.clone()),
        &comp,
        1.0,
        Quality::default(),
        &Shown,
    );
    assert_ne!(small, Some(key(&doc, &comp, 1.0)));
}

fn wire(from: Uuid, from_port: &str, to: Uuid, to_port: &str) -> lumit_core::comp_graph::GraphEdge {
    lumit_core::comp_graph::GraphEdge {
        from,
        from_port: from_port.to_owned(),
        to,
        to_port: to_port.to_owned(),
    }
}

fn node_graph_doc() -> (Document, Composition, Uuid, Uuid, Uuid) {
    use lumit_core::comp_graph::{CompGraph, GraphInput, GraphNode, InputKind};
    let mut doc = Document::new();
    let solid = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: solid,
        name: "grey".into(),
        colour: LinearColour([0.5, 0.5, 0.5, 1.0]),
        width: 32,
        height: 32,
        extra: serde_json::Map::new(),
    }));
    let (read, input, out) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    let fx = lumit_core::fx::builtins::instantiate("exposure").unwrap();
    let fx_id = fx.id;
    let mut comp = comp_with(Vec::new());
    comp.graph = Some(CompGraph {
        widths: Vec::new(),
        notes: Vec::new(),
        ties: Vec::new(),
        looks: Default::default(),
        nodes: vec![
            GraphNode::Read {
                id: read,
                item: solid,
                custom_name: None,
            },
            GraphNode::Input {
                id: input,
                input: GraphInput {
                    id: "amount".into(),
                    label: "Amount".into(),
                    kind: InputKind::Number,
                    default: [1.0, 0.0, 0.0, 0.0],
                    min: -8.0,
                    max: 8.0,
                    unit: lumit_core::fx::params::Unit::Raw,
                    preview: None,
                },
            },
            GraphNode::Fx(fx),
            GraphNode::Output { id: out },
        ],
        edges: vec![
            wire(read, "output", fx_id, "input"),
            wire(input, "value", fx_id, "stops"),
            wire(fx_id, "output", out, "input"),
        ],
        layout: Vec::new(),
        exposed: Vec::new(),
        groups: Vec::new(),
    });
    (doc, comp, read, fx_id, input)
}

#[test]
fn content_edits_inside_a_node_graph_rename_the_frame() {
    use lumit_core::comp_graph::GraphNode;
    use lumit_core::model::EffectValue;
    let (doc, comp, read, fx_id, _) = node_graph_doc();
    let base = key(&doc, &comp, 1.0);

    let mut edited = comp.clone();
    if let Some(GraphNode::Fx(inst)) = edited
        .graph
        .as_mut()
        .and_then(|g| g.nodes.iter_mut().find(|n| n.id() == fx_id))
    {
        for p in &mut inst.params {
            if p.id == "stops" {
                p.value = EffectValue::Float(Property::fixed(2.0));
            }
        }
    }
    assert_ne!(base, key(&doc, &edited, 1.0), "a parameter is content");

    let mut rewired = comp.clone();
    if let Some(g) = rewired.graph.as_mut() {
        g.edges.retain(|e| e.from != read);
    }
    assert_ne!(base, key(&doc, &rewired, 1.0), "a wire is content");

    let mut moved_default = comp.clone();
    if let Some(GraphNode::Input { input, .. }) = moved_default.graph.as_mut().and_then(|g| {
        g.nodes
            .iter_mut()
            .find(|n| matches!(n, GraphNode::Input { .. }))
    }) {
        input.default = [3.0, 0.0, 0.0, 0.0];
    }
    assert_ne!(
        base,
        key(&doc, &moved_default, 1.0),
        "an Input's default is the value it bakes"
    );

    let mut swapped_doc = doc.clone();
    let other = Uuid::now_v7();
    swapped_doc.items.push(ProjectItem::Solid(SolidDef {
        id: other,
        name: "red".into(),
        colour: LinearColour([1.0, 0.0, 0.0, 1.0]),
        width: 32,
        height: 32,
        extra: serde_json::Map::new(),
    }));
    let mut swapped = comp.clone();
    if let Some(GraphNode::Read { item, .. }) = swapped
        .graph
        .as_mut()
        .and_then(|g| g.nodes.iter_mut().find(|n| n.id() == read))
    {
        *item = other;
    }
    assert_ne!(
        base,
        key(&swapped_doc, &swapped, 1.0),
        "a Read swapped to another item is another picture"
    );
}

#[test]
fn a_host_layers_frame_follows_the_graph_its_effect_applies() {
    use lumit_core::comp_graph::GraphNode;
    use lumit_core::model::EffectValue;
    let (mut doc, graph_comp, _, fx_id, _) = node_graph_doc();
    let graph_id = graph_comp.id;
    let graph = graph_comp.graph.clone().unwrap();
    doc.items.push(ProjectItem::Composition(graph_comp.into()));

    let mut inst = lumit_core::fx::builtins::instantiate("node_graph").unwrap();
    lumit_core::fx::effects::node_graph::bind(&mut inst, graph_id, &graph);
    let mut host = text_layer("host", 0.0, 5.0, 0.0);
    host.effects = vec![inst];
    let comp = comp_with(vec![host]);
    let base = key(&doc, &comp, 1.0);

    let mut moved = doc.clone();
    if let Some(g) = moved.comp_mut(graph_id).and_then(|c| c.graph.as_mut()) {
        g.layout.push((fx_id, [640.0, 480.0]));
    }
    assert_eq!(
        base,
        key(&moved, &comp, 1.0),
        "a box's position is presentation, not content"
    );

    let mut edited = doc.clone();
    if let Some(GraphNode::Fx(inst)) = edited
        .comp_mut(graph_id)
        .and_then(|c| c.graph.as_mut())
        .and_then(|g| g.nodes.iter_mut().find(|n| n.id() == fx_id))
    {
        for p in &mut inst.params {
            if p.id == "stops" {
                p.value = EffectValue::Float(Property::fixed(2.0));
            }
        }
    }
    assert_ne!(
        base,
        key(&edited, &comp, 1.0),
        "editing the graph must rename every frame that applies it"
    );

    let mut gone = doc.clone();
    gone.items
        .retain(|i| !matches!(i, ProjectItem::Composition(c) if c.id == graph_id));
    assert_ne!(
        base,
        key(&gone, &comp, 1.0),
        "a dangling graph is a different picture"
    );
}

fn precomp_layer(nested: Uuid) -> Layer {
    let mut l = text_layer("", 0.0, 10.0, 0.0);
    l.kind = LayerKind::Precomp { comp: nested };
    l
}

#[test]
fn a_retimed_precomps_key_follows_its_map() {
    let mut doc = Document::new();
    let mut mover = text_layer("inner", 0.0, 10.0, 0.0);
    mover.transform.position_x = Property {
        animation: Animation::Keyframed(vec![
            Keyframe {
                time: Rational::ZERO,
                value: 0.0,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            },
            Keyframe {
                time: Rational::new(10, 1).unwrap(),
                value: 1000.0,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            },
        ]),
        extra: serde_json::Map::new(),
    };
    let nested = comp_with(vec![mover]);
    let nested_id = nested.id;
    doc.items.push(ProjectItem::Composition(nested.into()));

    let plain = comp_with(vec![precomp_layer(nested_id)]);
    let mut halved = precomp_layer(nested_id);
    halved.retime = Some(linear_retime(&[(0.0, 0.0), (10.0, 5.0)]));
    let slow = comp_with(vec![halved]);
    assert_ne!(
        key(&doc, &slow, 4.0),
        key(&doc, &plain, 4.0),
        "a retimed Precomp shows another moment, so it names another frame"
    );
    assert_eq!(
        key(&doc, &slow, 4.0),
        key(&doc, &plain, 2.0),
        "and the moment it shows is the one the map points at"
    );

    let mut frozen = precomp_layer(nested_id);
    frozen.retime = Some(linear_retime(&[(0.0, 2.0), (10.0, 2.0)]));
    let held = comp_with(vec![frozen]);
    assert_eq!(
        key(&doc, &held, 1.0),
        key(&doc, &held, 6.0),
        "two layer times on one source time are one frame"
    );
}

mod kept_lists;
mod nested_comps;
mod paint_keys;
mod past_views;
mod picture_free_edits;
mod seed_keys;
mod shape_reactions;

#[test]
fn a_layer_keys_by_the_shade_on_its_own_colour() {
    use lumit_core::anim::lanes::{Blend, Lane, Stack};
    use lumit_core::anim::{Animation, Property};

    let solid = lumit_core::model::SolidDef {
        id: Uuid::from_u128(3),
        name: "Card".into(),
        colour: lumit_core::model::LinearColour([0.5; 4]),
        width: 8,
        height: 8,
        extra: serde_json::Map::new(),
    };
    let mut doc = Document::new();
    let def = solid.id;
    doc.items.push(lumit_core::model::ProjectItem::Solid(solid));
    let shaded = |kind: usize, weight: Option<f64>| {
        let mut l = text_layer("Lumit", 0.0, 10.0, 0.0);
        if kind > 0 {
            l.kind = LayerKind::Solid { def };
        }
        if kind > 1 {
            l = lumit_core::sequence::placement::as_sequence(&l)
                .unwrap()
                .unwrap();
        }
        if let Some(weight) = weight {
            for p in l.transform.own_colour.iter_mut() {
                p.animation = Animation::Layered(Box::new(Stack {
                    base: Animation::Static(0.0),
                    lanes: vec![Lane {
                        id: def,
                        name: String::new(),
                        enabled: true,
                        linked: false,
                        blend: Blend::Multiply,
                        value: Property::fixed(0.0),
                        weight: Property::fixed(weight),
                    }],
                }));
            }
        }
        key(&doc, &comp_with(vec![l]), 1.0)
    };
    for kind in 0..3 {
        assert_ne!(shaded(kind, None), shaded(kind, Some(50.0)));
        assert_ne!(shaded(kind, Some(50.0)), shaded(kind, Some(60.0)));
    }
}
