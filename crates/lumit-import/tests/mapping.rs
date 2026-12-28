//! The structural mapping, end to end: a capture becomes a document
//! (docs/11-AE-IMPORT.md, docs/impl/ae-import.md §4, §6).
//!
//! Two fixtures feed these tests, and the split is deliberate.
//! `synthetic.lum-bundle` is the *ordinary* half of an After Effects
//! project — the things that map — and `edges.lum-bundle` is the awkward half:
//! the blend modes with no equivalent, the layer kinds the fidelity matrix
//! grades below lossless, and the four ways a capture can be damaged. Between
//! them every bullet of the mapping has an assertion, and the second one exists
//! mostly to prove the standing rule: **an import never fails**.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use lumit_core::anim::{Animation, SideInterp};
use lumit_core::model::{
    BlendMode, Composition, Document, EffectNamespace, EffectValue, Layer, LayerKind, MatteChannel,
    ProjectItem,
};
use lumit_core::shape::modifier::{ModifierKind, ShapeEntry};
use lumit_core::time::Rational;
use lumit_import::{map::map_capture, report::ImportReport, report::Reason};

fn mapped(fixture: &str) -> (Document, ImportReport) {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(fixture);
    let bundle = lumit_import::open_bundle(&path).expect("the fixture opens");
    map_capture(&bundle.capture)
}

fn comp<'a>(doc: &'a Document, name: &str) -> &'a Composition {
    doc.items
        .iter()
        .find_map(|item| match item {
            ProjectItem::Composition(c) if c.name == name => Some(c),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no composition named {name}"))
}

fn layer<'a>(comp: &'a Composition, name: &str) -> &'a Layer {
    comp.layers
        .iter()
        .find(|l| l.name == name)
        .unwrap_or_else(|| panic!("no layer named {name}"))
}

fn item_id(doc: &Document, name: &str) -> uuid::Uuid {
    doc.items
        .iter()
        .find(|i| i.name() == name)
        .unwrap_or_else(|| panic!("no item named {name}"))
        .id()
}

/// Whether any report row's reason satisfies `f` — the shape most assertions
/// here take, because a row's *path* is prose and its reason is the fact.
fn reported(report: &ImportReport, f: impl Fn(&Reason) -> bool) -> bool {
    report.rows.iter().any(|row| f(&row.reason))
}

fn keys(property: &lumit_core::anim::Property) -> Vec<lumit_core::anim::Keyframe> {
    match &property.animation {
        Animation::Keyframed(keys) => keys.clone(),
        other => panic!("not keyframed: {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// The ordinary half
// ---------------------------------------------------------------------------

/// **Stacking order, kinds, parenting and every switch that has a
/// counterpart.**
///
/// Parenting is by *index* in the capture and by id in the document, and the
/// index can point anywhere in the stack — including at a layer that has not
/// been built yet — which is why the ids are handed out before anything is
/// mapped. A parent resolved to the wrong row is a rig that moves the wrong
/// things.
#[test]
fn the_layer_stack_keeps_its_order_kinds_parenting_and_switches() {
    let (doc, _) = mapped("synthetic.lum-bundle");
    let main = comp(&doc, "Main");

    let names: Vec<&str> = main.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Nested", "clip.mp4", "Black Solid 1"], "top first");

    let precomp = layer(main, "Nested");
    assert_eq!(
        precomp.kind,
        LayerKind::Precomp {
            comp: item_id(&doc, "Nested")
        }
    );
    assert_eq!(precomp.blend, BlendMode::Screen);
    assert!(precomp.switches.collapse);
    assert!(precomp.switches.motion_blur);
    assert_eq!(precomp.label, 8);

    let clip = layer(main, "clip.mp4");
    assert_eq!(
        clip.kind,
        LayerKind::Footage {
            item: item_id(&doc, "clip.mp4")
        }
    );
    assert_eq!(clip.parent, Some(layer(main, "Black Solid 1").id));
    assert!(clip.switches.shy);
    assert_eq!(clip.in_point.0, Rational::ZERO);
    assert_eq!(clip.out_point.0, Rational::new(8, 1).unwrap());

    let solid = layer(main, "Black Solid 1");
    assert_eq!(
        solid.kind,
        LayerKind::Solid {
            def: item_id(&doc, "Black Solid 1")
        }
    );
    // The video switch of a layer used as somebody's matte is preserved as it
    // stood in After Effects (docs/11 §3), not forced back on.
    assert!(!solid.switches.visible);
    assert!(solid.switches.locked);
}

/// **A layer's audio level comes across, and an unbalanced pair says so.**
///
/// After Effects gives a layer one level per channel and Lumit gives it one,
/// so a mix that rides the two apart cannot arrive whole — the left channel
/// does, and the row carries what the right one was. What this really guards
/// is the flat case underneath it: a level read as 0 dB plays a song mixed
/// twenty decibels down at full.
#[test]
fn a_layers_audio_level_comes_across_and_an_unbalanced_pair_is_reported() {
    let (doc, report) = mapped("synthetic.lum-bundle");
    let clip = layer(comp(&doc, "Main"), "clip.mp4");
    assert!(
        (clip.volume_db.value_at(0.0) - -6.0).abs() < 1e-9,
        "the left channel's level, not a flat nought"
    );
    assert!(reported(&report, |r| matches!(
        r,
        Reason::AudioLevelsDiffer { left, right }
            if (left - -6.0).abs() < 1e-9 && (right - -12.0).abs() < 1e-9
    )));

    // A layer After Effects said nothing about stays at unity.
    let solid = layer(comp(&doc, "Main"), "Black Solid 1");
    assert_eq!(solid.volume_db.value_at(0.0), 0.0);
}

/// **A placeholder's parameters are real Lumit properties: they animate, and
/// what has no property shape is kept verbatim.**
///
/// docs/11 §6 in full, on a third-party effect that will never be in the table:
/// the keyframed Speed becomes a keyframed property, the colour becomes a
/// colour, the unreadable blob and the layer reference are kept in the `ae`
/// namespace, and the whole thing is switched off exactly as it was.
#[test]
fn a_placeholders_parameters_animate_and_nothing_is_dropped() {
    let (doc, report) = mapped("edges.lum-bundle");
    let third = layer(comp(&doc, "Edges"), "Third party");
    let fx = &third.effects[0];

    assert_eq!(fx.effect.namespace, EffectNamespace::Placeholder);
    assert_eq!(fx.effect.match_name, "RE:Vision Twixtor");
    assert_eq!(fx.custom_name.as_deref(), Some("Twixtor Pro"));
    assert!(!fx.enabled, "a switched-off effect imports switched off");

    let EffectValue::Float(speed) = fx
        .param("RE:Vision Twixtor-0001")
        .expect("the Speed parameter")
    else {
        panic!("Speed is a float");
    };
    assert_eq!(keys(speed).len(), 2);
    assert_eq!(speed.value_at(2.0), 25.0);
    assert!(matches!(
        fx.param("RE:Vision Twixtor-0002"),
        Some(EffectValue::Colour(_))
    ));

    let carried = fx
        .extra
        .get("ae")
        .and_then(|ae| ae.get("params"))
        .and_then(|p| p.as_array())
        .expect("the unmappable leaves are kept whole");
    assert_eq!(carried.len(), 2, "the blob and the layer reference");
    assert!(reported(&report, |r| matches!(
        r,
        Reason::PropertyUnreadable { match_name } if match_name == "RE:Vision Twixtor-0003"
    )));
}

// ---------------------------------------------------------------------------
// The awkward half
// ---------------------------------------------------------------------------

/// **A legacy matte resolves to the layer above.**
///
/// The older After Effects form says only "I have a matte"; which layer is
/// implied by the stack. Resolving it here is what lets both generations
/// arrive as one thing.
#[test]
fn a_legacy_matte_resolves_to_the_layer_above() {
    let (doc, _) = mapped("edges.lum-bundle");
    let edges = comp(&doc, "Edges");
    let matte = layer(edges, "Legacy matte user").matte.expect("a matte");

    assert_eq!(matte.layer, layer(edges, "Reversed").id, "the layer above");
    assert_eq!(matte.channel, MatteChannel::Luma);
    assert!(!matte.inverted);
}

/// **Key times are measured from the layer's own start, not the
/// composition's.**
///
/// After Effects reports a layer property's key times on the composition's
/// clock; Lumit stores them on the layer's, which begins at its start offset.
/// A layer dragged two seconds down the timeline would otherwise import with
/// its animation two seconds into the future.
#[test]
fn key_times_are_measured_from_the_layers_own_start() {
    let (doc, _) = mapped("edges.lum-bundle");
    let shifted = layer(comp(&doc, "Edges"), "Shifted");
    assert_eq!(shifted.start_offset.0, Rational::new(2, 1).unwrap());

    let rotation = keys(&shifted.transform.rotation);
    assert_eq!(
        rotation[0].time,
        Rational::ZERO,
        "layer time, not comp time"
    );
    assert_eq!(rotation[1].time, Rational::new(1, 1).unwrap());
    assert_eq!(shifted.transform.rotation.value_at(0.0), 0.0);
    assert_eq!(shifted.transform.rotation.value_at(1.0), 90.0);
}

/// **Nothing damaged fails the import.**
///
/// An item with no kind, a composition the walk never described, a layer with
/// no place in the stack, a parent and a matte pointing at layers that are not
/// there, a bar with no length. Every one of them is a row and the project
/// still opens — which is the standing rule of docs/impl/ae-import.md §4 and
/// the reason this test exists at all.
#[test]
fn a_damaged_capture_skips_the_broken_parts_and_still_imports() {
    let (doc, report) = mapped("edges.lum-bundle");

    // Six of the seven items; the one with no kind was skipped.
    assert_eq!(doc.items.len(), 6);
    assert!(reported(&report, |r| matches!(r, Reason::ItemUnreadable)));

    // A comp the walk described only in part still imports, at a stated
    // default rather than at a rate of nothing per second.
    let vague = comp(&doc, "Vague");
    assert_eq!((vague.frame_rate.num(), vague.frame_rate.den()), (25, 1));
    assert_eq!(vague.duration.0, Rational::new(10, 1).unwrap());
    assert!(reported(&report, |r| matches!(
        r,
        Reason::CompFrameRateGuessed { .. }
    )));
    assert!(reported(&report, |r| matches!(
        r,
        Reason::CompDurationGuessed { .. }
    )));

    // An audio layer is a footage layer carrying its audio (docs/01 §2).
    assert_eq!(
        layer(vague, "Voiceover").kind,
        LayerKind::Footage {
            item: item_id(&doc, "missing.mov")
        }
    );
    assert!(reported(&report, |r| matches!(
        r,
        Reason::AudioLayerAsFootage
    )));

    // The composition nothing described still exists, so anything naming it
    // resolves.
    let ghost = comp(&doc, "Ghost");
    assert!(ghost.layers.is_empty());
    assert!(reported(&report, |r| matches!(r, Reason::CompMissing)));

    // Sixteen of the seventeen layers; the one with no index was skipped.
    let edges = comp(&doc, "Edges");
    assert_eq!(edges.layers.len(), 16);
    assert!(reported(&report, |r| matches!(r, Reason::LayerUnreadable)));

    let orphan = layer(edges, "Orphan");
    assert_eq!(orphan.parent, None);
    assert_eq!(orphan.matte, None);
    assert!(reported(&report, |r| matches!(
        r,
        Reason::ParentMissing { index } if *index == 99
    )));
    assert!(reported(&report, |r| matches!(
        r,
        Reason::MatteTargetMissing { index } if *index == 99
    )));

    // A bar with no length is not a layer the model can hold.
    let weird = layer(edges, "Weird");
    assert!(weird.out_point > weird.in_point);
    assert!(reported(&report, |r| matches!(
        r,
        Reason::LayerSpanRepaired
    )));

    // And the comp-level differences that are facts rather than damage.
    assert!(reported(&report, |r| matches!(
        r,
        Reason::PixelAspectIgnored { .. }
    )));
    assert!(reported(&report, |r| matches!(
        r,
        Reason::CompStartIgnored { .. }
    )));
    assert!(reported(&report, |r| matches!(
        r,
        Reason::RendererUnrecognised { renderer } if renderer == "ADBE Ernst"
    )));
    assert!(reported(&report, |r| matches!(
        r,
        Reason::NestedPreserveIgnored { fps: true, .. }
    )));
    assert!(reported(&report, |r| matches!(
        r,
        Reason::ProjectBlendingDiffers { bits: 8 }
    )));
    assert!(reported(&report, |r| matches!(
        r,
        Reason::MediaMissing { .. }
    )));
    assert!(reported(&report, |r| matches!(r, Reason::MediaPlaceholder)));
}

/// **An After Effects image sequence becomes a Lumit image sequence**.
///
/// The mapping is small but load-bearing in two directions. It has to carry
/// the fact through — a run of stills that imports as a single still shows one
/// frame for a shot that is a thousand — and it has to carry the *folder*, not
/// a file, because the folder is all the .aep names. Turning that folder into
/// the run's first frame is resolution's job, and it happens on open.
#[test]
fn an_after_effects_image_sequence_maps_to_a_sequence_item() {
    let mut capture = lumit_import::capture::Capture::default();
    capture.items.push(lumit_import::capture::Item {
        id: Some(1),
        name: Some("Depth".into()),
        kind: Some("footage".into()),
        path: Some("/media/Cine3/Depth".into()),
        is_sequence: Some(true),
        sequence_prefix: Some("Depth".into()),
        sequence_suffix: Some("_depth.exr".into()),
        ..Default::default()
    });
    capture.items.push(lumit_import::capture::Item {
        id: Some(2),
        name: Some("World.avi".into()),
        kind: Some("footage".into()),
        path: Some("/media/Cine3/World.avi".into()),
        is_still: Some(false),
        ..Default::default()
    });
    for (id, name, still) in [(3, "shot_[1-9].png", false), (4, "plate.png", true)] {
        capture.items.push(lumit_import::capture::Item {
            id: Some(id),
            name: Some(name.into()),
            kind: Some("footage".into()),
            path: Some(format!("/media/Cine3/{id}/shot_0001.png")),
            is_still: Some(still),
            ..Default::default()
        });
    }

    let (doc, _) = lumit_import::map::map_capture(&capture);
    let footage = |name: &str| match doc.item(item_id(&doc, name)) {
        Some(ProjectItem::Footage(f)) => f.clone(),
        other => panic!("expected footage, got {other:?}"),
    };

    let run = footage("Depth");
    assert_eq!(
        run.sequence_fps(),
        Some((25, 1)),
        "stills carry no rate, and the .aep's conform rate is a preference \
         rather than a fact in the file — so it is the default"
    );
    assert_eq!(
        run.media.relative_path, "/media/Cine3/Depth",
        "the folder the run lives in, which is what the alias names"
    );
    let ae = run.extra.get("ae").expect("an ae namespace");
    assert_eq!(ae.get("sequence_prefix"), Some(&serde_json::json!("Depth")));
    assert_eq!(
        ae.get("sequence_suffix"),
        Some(&serde_json::json!("_depth.exr"))
    );

    assert_eq!(
        footage("World.avi").sequence,
        None,
        "a clip in the same folder is still one file"
    );
    assert!(
        footage("shot_[1-9].png").sequence.is_some(),
        "from Lumit Bridge"
    );
    assert_eq!(footage("plate.png").sequence, None);
}

#[test]
fn outlines_and_gradients_follow_the_groups_they_are_painted_in() {
    let node = |name: &str, value: serde_json::Value| serde_json::json!({ "match_name": name, "value": value });
    let list = |name: &str, group: serde_json::Value| serde_json::json!({ "match_name": name, "group": group });
    let moved = |name: &str, from: [f64; 2], to: [f64; 2]| {
        serde_json::json!({ "match_name": name, "keyframes": [
            { "t": 0.0, "v": from, "in_interp": "LINEAR", "out_interp": "LINEAR" },
            { "t": 1.0, "v": to, "in_interp": "LINEAR", "out_interp": "LINEAR" }
        ] })
    };
    let ellipse = || list("ADBE Vector Shape - Ellipse", serde_json::json!([]));
    let stroke = || {
        list(
            "ADBE Vector Graphic - Stroke",
            serde_json::json!([node("ADBE Vector Stroke Width", 10.0.into())]),
        )
    };
    let group = |contents: serde_json::Value, transform: serde_json::Value| {
        list(
            "ADBE Vector Group",
            serde_json::json!([
                list("ADBE Vectors Group", contents),
                list(
                    "ADBE Vector Transform Group",
                    serde_json::json!([transform])
                )
            ]),
        )
    };
    let scale = "ADBE Vector Scale";
    let flipped = node(scale, serde_json::json!([-100.0, 100.0]));
    let doubled = node(scale, serde_json::json!([200.0, 200.0]));
    let ramp = list(
        "ADBE Vector Graphic - G-Fill",
        serde_json::json!([node("ADBE Vector Blend Mode", 4.0.into())]),
    );
    let roots = [
        serde_json::json!([group(serde_json::json!([ellipse(), stroke()]), flipped)]),
        serde_json::json!([group(
            serde_json::json!([ellipse(), stroke()]),
            moved(scale, [0.0, 0.0], [100.0, 100.0])
        )]),
        serde_json::json!([group(serde_json::json!([ellipse()]), doubled), stroke()]),
        serde_json::json!([group(
            serde_json::json!([ellipse(), ramp]),
            moved("ADBE Vector Position", [0.0, 0.0], [500.0, 0.0])
        )]),
    ];
    let layers: Vec<serde_json::Value> = roots
        .iter()
        .enumerate()
        .map(|(i, root)| {
            serde_json::json!({
                "index": i + 1, "name": i.to_string(), "kind": "shape", "in_point": 0.0, "out_point": 4.0,
                "properties": [{ "match_name": "ADBE Root Vectors Group", "group": root }]
            })
        })
        .collect();
    let capture = serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Main" }],
        "comps": [{ "id": 1, "width": 1920, "height": 1080, "fps": 25.0, "duration": 4.0, "layers": layers }]
    }))
    .expect("the capture parses");
    let (doc, report) = map_capture(&capture);
    let art = |name: &str| {
        let LayerKind::Shape { contents } = &layer(comp(&doc, "Main"), name).kind else {
            panic!("a shape layer");
        };
        lumit_core::shape::modifier::items(contents)[0].clone()
    };
    assert_eq!(art("0").stroke_width.value_at(0.0), 10.0, "flipped");
    let grown = art("1").stroke_width;
    assert_eq!(
        [0.0, 0.5, 1.0].map(|t| grown.value_at(t).round()),
        [0.0, 5.0, 10.0]
    );
    assert_eq!(
        art("2").stroke_width.value_at(0.0),
        10.0,
        "outside the group"
    );
    let start = art("3").gradient_start_x;
    assert_eq!(start.value_at(1.0) - start.value_at(0.0), 500.0);
    assert!(reported(&report, |r| matches!(
        r,
        Reason::ShapeOperatorNotCarried { name } if name == "Blend Mode"
    )));
}

/// **A tracked camera arrives with its motion** (docs/11 Â§3).
///
/// The camera every tracker writes â€” HLAE, SynthEyes, a 3D application's
/// exporter â€” keys three things and only three: Position, Orientation and
/// Zoom. The whole lot used to be thrown away wholesale whenever the exporter
/// had also hung an expression on the property, which is how a time-remapped
/// camera is written.
///
/// So this is the shape of a real tracked camera, keyframe for keyframe: the
/// orientation on its own lanes, turning between keys as After Effects turns
/// it, the zoom out of the options group, and the After Effects expression
/// switched off with its text kept, so what drives the camera is the motion
/// that was tracked.
#[test]
fn a_tracked_cameras_keyframes_arrive_on_the_orientation_lanes_and_the_zoom() {
    let (doc, report) = map_capture(&camera_capture());
    let camera = layer(comp(&doc, "Track"), "Camera");

    // Position, three axes off one After Effects property.
    assert_eq!(keys(&camera.transform.position_x).len(), 3);
    assert_eq!(keys(&camera.transform.position_z).len(), 3);
    assert_eq!(keys(&camera.transform.position_x)[1].value, 20.0);
    assert_eq!(keys(&camera.transform.position_z)[2].value, 300.0);

    let orientation = [[10.0, 40.0, 1.0], [20.0, 45.0, 2.0], [30.0, 50.0, 3.0]];
    let [ox, oy, oz] = camera.transform.orientation.each_ref().map(keys);
    for (n, o) in orientation.into_iter().enumerate() {
        assert_eq!([ox[n].value, oy[n].value, oz[n].value], o, "key {n}");
        let turn = lumit_turn(camera, ox[n].time.to_f64());
        assert!(same_turn(turn, ae_turn(o, [0.0; 3])), "key {n}");
    }
    assert_eq!(ox[0].interp_out, SideInterp::Linear);
    assert!(is_still_zero(&camera.transform.rotation_x));
    // Between keys it takes the one shortest turn, as After Effects does,
    // halfway round at halfway.
    let at = |t: f64| camera.transform.orientation_at(t, &|p| p.value_at(t));
    let between = lumit_core::camera::turn_between_deg;
    let (a, mid, b) = (at(0.0), at(0.5), at(1.0));
    assert!((between(a, mid) - between(a, b) / 2.0).abs() < 1e-6);
    assert!((between(mid, b) - between(a, b) / 2.0).abs() < 1e-6);
    assert_eq!(oy[1].interp_out, SideInterp::Hold);
    assert_eq!(at(1.5), at(1.0));

    let LayerKind::Camera { zoom, .. } = &camera.kind else {
        panic!("a camera");
    };
    let zoom = keys(zoom);
    assert_eq!(zoom.len(), 3);
    assert_eq!(zoom[0].value, 1000.0);
    assert_eq!(zoom[2].value, 1400.0);

    assert!(reported(&report, |r| matches!(
        r,
        Reason::ExpressionOverKeys { source } if source.contains("thisComp")
    )));
    assert_eq!(
        camera
            .transform
            .position_x
            .extra
            .get("ae")
            .and_then(|ae| ae.get("expression"))
            .and_then(serde_json::Value::as_str)
            .map(|e| e.contains("thisComp")),
        Some(true)
    );
}

/// **A 3D layer turned on both X and Y faces where After Effects faces it.**
///
/// After Effects turns by `Rx · Ry · Rz`, with Orientation outside that, and
/// Lumit by `Ry · Rx · Rz`. An imported layer turns in After Effects' order,
/// so its angles come across as they are. The matrix is the check, X at a
/// quarter turn included, where Lumit's own Y and Z would be one turn.
#[test]
fn a_3d_layer_turned_on_x_and_y_faces_where_after_effects_faces_it() {
    let turned = |index: u32, orientation: [f64; 3], [x, y, z]: [f64; 3]| {
        let float = |name: &str, v: f64| serde_json::json!({ "match_name": name, "value_type": "float", "value": v });
        serde_json::json!({
            "index": index,
            "name": format!("Turned {index}"),
            "kind": "null",
            "in_point": 0.0,
            "out_point": 4.0,
            "switches": { "three_d": true },
            "properties": [{
                "match_name": "ADBE Transform Group",
                "group": [
                    { "match_name": "ADBE Anchor Point", "value_type": "point3", "value": [5.0, 6.0, 7.0] },
                    { "match_name": "ADBE Scale", "value_type": "point3", "value": [100.0, 100.0, 50.0] },
                    { "match_name": "ADBE Orientation", "value_type": "point3", "value": orientation },
                    float("ADBE Rotate X", x),
                    float("ADBE Rotate Y", y),
                    float("ADBE Rotate Z", z)
                ]
            }]
        })
    };
    let cases = [
        ([0.0, 0.0, 0.0], [30.0, 45.0, 0.0]),
        ([0.0, 0.0, 0.0], [90.0, 45.0, 30.0]),
        ([10.0, 0.0, 20.0], [30.0, 45.0, -15.0]),
        // Straight down, where Lumit's Y and Z name the same turn.
        ([90.0, 0.0, 0.0], [0.0, 0.0, 30.0]),
    ];
    let layers: Vec<_> = (1..)
        .zip(cases)
        .map(|(i, (o, r))| turned(i, o, r))
        .collect();
    let capture: lumit_import::capture::Capture = serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Turns" }],
        "comps": [{ "id": 1, "width": 1920, "height": 1080, "fps": 25.0, "duration": 4.0, "layers": layers }]
    }))
    .expect("the capture parses");

    let (doc, _) = map_capture(&capture);
    for (i, (o, r)) in (1..).zip(cases) {
        let turned = layer(comp(&doc, "Turns"), &format!("Turned {i}"));
        assert!(
            same_turn(lumit_turn(turned, 0.0), ae_turn(o, r)),
            "orientation {o:?}, rotation {r:?}"
        );
        let tr = &turned.transform;
        assert!(tr.after_effects_order);
        assert_eq!(tr.orientation.each_ref().map(|p| p.value_at(0.0)), o);
        let rows = [&tr.rotation_x, &tr.rotation_y, &tr.rotation].map(|p| p.value_at(0.0));
        assert_eq!(rows, r);
        assert_eq!(
            (tr.anchor_z.value_at(0.0), tr.scale_z.value_at(0.0)),
            (7.0, 50.0)
        );
    }
}

type Mat3 = lumit_core::camera::Mat3;

fn ae_turn(orientation: [f64; 3], rotation: [f64; 3]) -> Mat3 {
    use lumit_core::camera::rotation as lumit;
    let mul = |a: Mat3, b: Mat3| {
        let mut out = [[0.0; 3]; 3];
        for (r, row) in out.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = (0..3).map(|k| a[r][k] * b[k][c]).sum();
            }
        }
        out
    };
    let xyz = |[x, y, z]: [f64; 3]| {
        mul(
            mul(lumit((x, 0.0, 0.0)), lumit((0.0, y, 0.0))),
            lumit((0.0, 0.0, z)),
        )
    };
    mul(xyz(orientation), xyz(rotation))
}

fn lumit_turn(layer: &Layer, t: f64) -> Mat3 {
    let tr = &layer.transform;
    let orientation = tr.orientation_at(t, &|p| p.value_at(t));
    lumit_core::camera::rotation(lumit_core::camera::oriented(
        orientation,
        (
            tr.rotation_x.value_at(t),
            tr.rotation_y.value_at(t),
            tr.rotation.value_at(t),
        ),
        tr.after_effects_order,
    ))
}

fn is_still_zero(p: &lumit_core::anim::Property) -> bool {
    p.animation == lumit_core::anim::Animation::Static(0.0)
}

fn same_turn(a: Mat3, b: Mat3) -> bool {
    let mut cells = a.iter().flatten().zip(b.iter().flatten());
    cells.all(|(a, b)| (a - b).abs() < 1e-9)
}

fn camera_capture() -> lumit_import::capture::Capture {
    const EXPRESSION: &str = r#"valueAtTime(thisComp.layer("Remap").timeRemap)"#;
    let key = |t: f64, v: serde_json::Value, out: &str| serde_json::json!({ "t": t, "v": v, "in_interp": "LINEAR", "out_interp": out });
    serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Track" }],
        "comps": [{
            "id": 1,
            "width": 1920,
            "height": 1080,
            "fps": 25.0,
            "duration": 4.0,
            "layers": [{
                "index": 1,
                "name": "Camera",
                "kind": "camera",
                "in_point": 0.0,
                "out_point": 4.0,
                "auto_orient": "NO_AUTO_ORIENT",
                "properties": [
                    {
                        "match_name": "ADBE Transform Group",
                        "group": [
                            {
                                "match_name": "ADBE Position",
                                "value_type": "point3",
                                "expression": EXPRESSION,
                                "expression_enabled": true,
                                "keyframes": [
                                    key(0.0, serde_json::json!([10.0, 100.0, 200.0]), "LINEAR"),
                                    key(1.0, serde_json::json!([20.0, 110.0, 250.0]), "LINEAR"),
                                    key(2.0, serde_json::json!([30.0, 120.0, 300.0]), "LINEAR")
                                ]
                            },
                            {
                                "match_name": "ADBE Orientation",
                                "value_type": "point3",
                                "expression": EXPRESSION,
                                "expression_enabled": true,
                                "keyframes": [
                                    key(0.0, serde_json::json!([10.0, 40.0, 1.0]), "LINEAR"),
                                    key(1.0, serde_json::json!([20.0, 45.0, 2.0]), "HOLD"),
                                    key(2.0, serde_json::json!([30.0, 50.0, 3.0]), "LINEAR")
                                ]
                            }
                        ]
                    },
                    {
                        "match_name": "ADBE Camera Options Group",
                        "group": [{
                            "match_name": "ADBE Camera Zoom",
                            "value_type": "float",
                            "expression": EXPRESSION,
                            "expression_enabled": true,
                            "keyframes": [
                                key(0.0, serde_json::json!(1000.0), "LINEAR"),
                                key(1.0, serde_json::json!(1200.0), "LINEAR"),
                                key(2.0, serde_json::json!(1400.0), "LINEAR")
                            ]
                        }]
                    }
                ]
            }]
        }]
    }))
    .expect("the capture parses")
}

/// **An effect is measured against the layer, not against the composition**.
///
/// After Effects runs an effect on the layer's own raster, so Motion Tile's
/// four per cents are per cents of *that* frame and its Tile Center is a point
/// in it. The capture below is the shape the owner's project has: a 2560 × 1088
/// precomp placed in a 1920 × 816 comp, with a Motion Tile whose only touched
/// control is Output Width — everything else left at After Effects' default,
/// and therefore absent from the capture entirely. Read against the comp, the
/// defaults landed at the comp's middle and the comp's width, so the tile was
/// cut from up and to the left of the layer's centre and the window with it;
/// that is the offset the effect showed. Read against the layer, every number
/// is the one After Effects means.
#[test]
fn a_motion_tile_is_measured_against_its_own_layer_not_the_composition() {
    let capture: lumit_import::capture::Capture = serde_json::from_value(serde_json::json!({
        "items": [
            { "id": 1, "kind": "comp", "name": "Clips" },
            { "id": 2, "kind": "comp", "name": "Border" }
        ],
        "comps": [
            { "id": 2, "width": 2560, "height": 1088, "fps": 25.0, "duration": 4.0, "layers": [] },
            {
                "id": 1,
                "width": 1920,
                "height": 816,
                "fps": 25.0,
                "duration": 4.0,
                "layers": [{
                    "index": 1,
                    "name": "Border",
                    "kind": "precomp",
                    "source_id": 2,
                    "in_point": 0.0,
                    "out_point": 4.0,
                    "properties": [{
                        "match_name": "ADBE Effect Parade",
                        "group": [{
                            "match_name": "ADBE Tile",
                            "name": "Motion Tile",
                            "group": [{
                                "match_name": "ADBE Tile-0004",
                                "name": "Output Width",
                                "value_type": "float",
                                "value": 125.0
                            }]
                        }]
                    }]
                }]
            }
        ]
    }))
    .expect("the capture parses");

    let (doc, _report) = map_capture(&capture);
    let tile = &layer(comp(&doc, "Clips"), "Border").effects[0];
    assert_eq!(tile.effect.match_name, "tile");
    let at = |id: &str| tile.float_at(id, 0.0).expect("a float parameter");
    assert_eq!((at("tile_centre_x"), at("tile_centre_y")), (1280.0, 544.0));
    assert_eq!((at("tile_width"), at("tile_height")), (2560.0, 1088.0));
    assert_eq!(at("output_width"), 3200.0);
    assert_eq!(at("output_height"), 1088.0);
    assert!(matches!(
        tile.param("horizontal_phase_shift"),
        Some(EffectValue::Bool(true))
    ));
}

#[test]
fn an_ambient_light_keeps_its_kind_and_its_keyframes() {
    let (doc, report) = mapped("edges.lum-bundle");
    let LayerKind::Light { light } = &layer(comp(&doc, "Edges"), "Key light").kind else {
        panic!("a light");
    };
    assert_eq!(light.kind, lumit_core::model::LightKind::Ambient);
    assert_eq!(
        comp(&doc, "Edges").lighting,
        lumit_core::model::CompLighting::AfterEffects { linear: false },
        "lit as After Effects lights it"
    );
    assert_eq!(keys(&light.intensity).len(), 2);
    assert_eq!(light.intensity.value_at(2.0), 150.0);
    let green = keys(&light.colour[1]);
    assert_eq!(green.len(), 2);
    assert!(
        (green[1].value - 0.214).abs() < 1e-3,
        "half grey, made linear"
    );
    assert!(!reported(&report, |r| matches!(
        r,
        Reason::LightKindApproximated { .. }
    )));
}

#[test]
fn text_on_a_path_runs_along_the_mask_it_names() {
    let mask = |name: &str| {
        serde_json::json!({
            "match_name": "ADBE Mask Atom",
            "name": name,
            "mask": { "mode": "NONE" },
            "group": [{
                "match_name": "ADBE Mask Shape",
                "value_type": "shape",
                "value": {
                    "vertices": [[0.0, 0.0], [400.0, 0.0]],
                    "in_tangents": [[0.0, 0.0], [0.0, 0.0]],
                    "out_tangents": [[0.0, 0.0], [0.0, 0.0]],
                    "closed": false
                }
            }]
        })
    };
    let capture: lumit_import::capture::Capture = serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Words" }],
        "comps": [{
            "id": 1,
            "width": 1920,
            "height": 1080,
            "fps": 25.0,
            "duration": 4.0,
            "layers": [{
                "index": 1,
                "name": "Title",
                "kind": "text",
                "in_point": 0.0,
                "out_point": 4.0,
                "properties": [
                    { "match_name": "ADBE Mask Parade", "group": [mask("Mask 1"), mask("Mask 2")] },
                    {
                        "match_name": "ADBE Text Properties",
                        "group": [
                            {
                                "match_name": "ADBE Text Document",
                                "value_type": "text_document",
                                "value": { "text": "Along", "fontSize": 40.0 }
                            },
                            {
                                "match_name": "ADBE Text Path Options",
                                "group": [
                                    { "match_name": "ADBE Text Path", "value_type": "mask", "value": 2 },
                                    { "match_name": "ADBE Text First Margin", "value_type": "float", "value": 30.0 }
                                ]
                            }
                        ]
                    }
                ]
            }]
        }]
    }))
    .unwrap();
    let (doc, report) = map_capture(&capture);
    let title = layer(comp(&doc, "Words"), "Title");
    let LayerKind::Text { document } = &title.kind else {
        panic!("a text layer");
    };
    assert_eq!(document.path, Some(title.masks[1].id));
    assert_eq!(document.path_offset.value_at(0.0), 30.0);
    assert!(!reported(&report, |r| matches!(
        r,
        Reason::TextStylingNotMapped
    )));
}

#[test]
fn keyed_words_keep_the_look_their_first_key_has() {
    let key = |t: f64, text: &str| {
        serde_json::json!({
            "t": t,
            "v": { "text": text, "fontSize": 40.0, "fillColor": [1.0, 0.0, 0.0], "justification": 7415 },
            "in_interp": "HOLD",
            "out_interp": "HOLD"
        })
    };
    let capture: lumit_import::capture::Capture = serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Words" }],
        "comps": [{
            "id": 1,
            "width": 1920,
            "height": 1080,
            "fps": 25.0,
            "duration": 4.0,
            "layers": [{
                "index": 1,
                "name": "Title",
                "kind": "text",
                "in_point": 0.0,
                "out_point": 4.0,
                "properties": [{
                    "match_name": "ADBE Text Properties",
                    "group": [{
                        "match_name": "ADBE Text Document",
                        "value_type": "text_document",
                        "keyframes": [key(0.0, "Get\u{3}ready"), key(1.0, "Go\u{3}now")]
                    }]
                }]
            }]
        }]
    }))
    .unwrap();
    let (doc, _) = map_capture(&capture);
    let LayerKind::Text { document } = &layer(comp(&doc, "Words"), "Title").kind else {
        panic!("a text layer");
    };
    let words = document.keys.as_ref().unwrap();
    assert_eq!(
        [words.word_at(0.0), words.word_at(2.0)],
        ["Get\nready", "Go\nnow"]
    );
    assert_eq!(document.size, 40.0);
    assert_eq!(document.fill.0, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(
        document.paragraph.align,
        lumit_core::text::TextAlign::Centre
    );
}

#[test]
fn a_rectangle_comes_in_as_a_rectangle_with_its_keys() {
    let key = |t: f64, v: serde_json::Value| serde_json::json!({ "t": t, "v": v, "in_interp": "LINEAR", "out_interp": "LINEAR" });
    let rect = serde_json::json!({
        "match_name": "ADBE Vector Shape - Rect",
        "name": "Rectangle Path 1",
        "group": [
            {
                "match_name": "ADBE Vector Rect Size",
                "value_type": "point",
                "keyframes": [key(0.0, serde_json::json!([100.0, 40.0])), key(2.0, serde_json::json!([300.0, 40.0]))]
            },
            { "match_name": "ADBE Vector Rect Position", "value_type": "point", "value": [10.0, 0.0] },
            {
                "match_name": "ADBE Vector Rect Roundness",
                "value_type": "float",
                "keyframes": [key(0.0, serde_json::json!(0.0)), key(2.0, serde_json::json!(20.0))]
            }
        ]
    });
    let group = serde_json::json!({
        "match_name": "ADBE Vector Group",
        "name": "Box",
        "group": [
            {
                "match_name": "ADBE Vectors Group",
                "group": [rect, { "match_name": "ADBE Vector Graphic - Fill", "name": "Fill 1", "group": [] }]
            },
            {
                "match_name": "ADBE Vector Transform Group",
                "group": [
                    { "match_name": "ADBE Vector Position", "value_type": "point", "value": [100.0, 50.0] },
                    { "match_name": "ADBE Vector Scale", "value_type": "point", "value": [200.0, 200.0] }
                ]
            }
        ]
    });
    let capture: lumit_import::capture::Capture = serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Shapes" }],
        "comps": [{
            "id": 1,
            "width": 1920,
            "height": 1080,
            "fps": 25.0,
            "duration": 4.0,
            "layers": [{
                "index": 1,
                "name": "Bar",
                "kind": "shape",
                "in_point": 0.0,
                "out_point": 4.0,
                "properties": [{ "match_name": "ADBE Root Vectors Group", "group": [group] }]
            }]
        }]
    }))
    .unwrap();
    let (doc, _) = map_capture(&capture);
    let LayerKind::Shape { contents } = &layer(comp(&doc, "Shapes"), "Bar").kind else {
        panic!("a shape layer");
    };
    let art = lumit_core::shape::modifier::items(contents);
    let rect = art[0].primitive.as_ref().expect("a rectangle");
    assert!(art[0].path_keys.is_empty());
    let at = |p: &lumit_core::anim::Property| {
        keys(p)
            .iter()
            .map(|k| (k.time, k.value))
            .collect::<Vec<_>>()
    };
    let (zero, two) = (Rational::ZERO, Rational::new(2, 1).unwrap());
    assert_eq!(at(&rect.width), [(zero, 200.0), (two, 600.0)]);
    assert_eq!(at(&rect.roundness), [(zero, 0.0), (two, 40.0)]);
    assert_eq!(rect.height.value_at(1.0), 80.0);
    assert_eq!(
        (rect.position_x.value_at(0.0), rect.position_y.value_at(0.0)),
        (120.0, 50.0)
    );
}

#[test]
fn a_morphing_path_arrives_with_its_own_keys() {
    let square =
        |s: f64| serde_json::json!({ "vertices": [[0.0, 0.0], [s, 0.0], [s, s]], "closed": true });
    let key = |t: f64, size: f64, out: &str| {
        serde_json::json!({
            "t": t, "v": square(size), "in_interp": "LINEAR", "out_interp": out,
            "out_ease": [{ "speed": 0.0, "influence": 80.0 }]
        })
    };
    let capture = serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Main" }],
        "comps": [{
            "id": 1, "name": "Main", "width": 640, "height": 360, "fps": 25.0, "duration": 8.0,
            "layers": [{
                "index": 1, "name": "Morph", "kind": "shape", "in_point": 0.0, "out_point": 8.0,
                "properties": [{ "match_name": "ADBE Root Vectors Group", "group": [{
                    "match_name": "ADBE Vector Group", "group": [
                        { "match_name": "ADBE Vectors Group", "group": [
                            { "match_name": "ADBE Vector Shape - Group", "group": [{
                                "match_name": "ADBE Vector Shape",
                                "keyframes": [key(0.0, 100.0, "BEZIER"), key(2.0, 200.0, "LINEAR"), key(3.0, 50.0, "LINEAR")]
                            }] },
                            { "match_name": "ADBE Vector Graphic - Fill", "group": [] }
                        ] },
                        { "match_name": "ADBE Vector Transform Group", "group": [
                            { "match_name": "ADBE Vector Position", "value_type": "point", "value": [100.0, 50.0] },
                            { "match_name": "ADBE Vector Scale", "value_type": "point", "value": [200.0, 200.0] }
                        ] }
                    ]
                }] }]
            }]
        }]
    }))
    .expect("the capture parses");
    let (doc, _) = map_capture(&capture);
    let LayerKind::Shape { contents } = &layer(comp(&doc, "Main"), "Morph").kind else {
        panic!("a shape layer");
    };
    let art = lumit_core::shape::modifier::items(contents)[0];
    let times: Vec<f64> = art.path_keys.iter().map(|k| k.time.to_f64()).collect();
    assert_eq!(times, [0.0, 2.0, 3.0]);
    let corner = |t: f64| art.path_at(t).vertices[1].pos.0;
    assert!((corner(0.0) - 300.0).abs() < 1e-9 && (corner(2.0) - 500.0).abs() < 1e-9);
    assert!((corner(2.5) - 350.0).abs() < 1e-9, "{}", corner(2.5));
    assert!(corner(0.4) < 330.0, "the ease is kept: {}", corner(0.4));
}

#[test]
fn an_eased_position_keeps_to_its_path_and_feather_keeps_its_keys() {
    let capture: lumit_import::capture::Capture = serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Main" }],
        "comps": [{
            "id": 1, "name": "Main", "width": 1920, "height": 1080, "fps": 25.0, "duration": 4.0,
            "layers": [{
                "index": 1, "name": "Slide", "kind": "null", "in_point": 0.0, "out_point": 4.0,
                "properties": [{
                    "match_name": "ADBE Transform Group", "group": [{
                        "match_name": "ADBE Position", "dimensions": 3,
                        "keyframes": [
                            { "t": 0.0, "v": [900.0, 500.0, 0.0],
                              "in_interp": "LINEAR", "out_interp": "BEZIER",
                              "out_ease": [{ "speed": 1200.0, "influence": 30.0 }] },
                            { "t": 1.0, "v": [300.0, 500.0, 0.0],
                              "in_interp": "BEZIER", "out_interp": "LINEAR",
                              "in_ease": [{ "speed": 0.0, "influence": 70.0 }] }
                        ]
                    }]
                }, {
                    "match_name": "ADBE Mask Parade", "group": [{
                        "match_name": "ADBE Mask Atom", "mask": { "mode": "ADD" }, "group": [{
                            "match_name": "ADBE Mask Feather", "value": [10.0, 30.0],
                            "keyframes": [
                                { "t": 0.0, "v": [10.0, 30.0] },
                                { "t": 1.0, "v": [50.0, 50.0] }
                            ]
                        }]
                    }]
                }]
            }]
        }]
    }))
    .expect("the capture parses");
    let (doc, _) = map_capture(&capture);
    let feather = &layer(comp(&doc, "Main"), "Slide").masks[0].feather;
    assert_eq!(
        [0.0, 0.5, 1.0].map(|t| feather.value_at(t)),
        [20.0, 35.0, 50.0]
    );
    let slide = &layer(comp(&doc, "Main"), "Slide").transform;
    let x: Vec<f64> = (0..=20)
        .map(|n| slide.position_x.value_at(f64::from(n) / 20.0))
        .collect();
    assert!(x.windows(2).all(|w| w[1] <= w[0] + 1e-9), "{x:?}");
    for n in 0..=20 {
        assert!((slide.position_y.value_at(f64::from(n) / 20.0) - 500.0).abs() < 1e-9);
    }
}

#[test]
fn a_run_of_roving_keys_is_eased_once() {
    let key = |t: f64, x: f64, side: (&str, &str), roving: bool| {
        serde_json::json!({
            "t": t, "v": [x, 0.0, 0.0], "in_interp": side.0, "out_interp": side.1, "roving": roving,
            "in_ease": [{ "speed": 0.0, "influence": 80.0 }], "out_ease": [{ "speed": 0.0, "influence": 80.0 }]
        })
    };
    let one = |index: u32, name: &str, keys: serde_json::Value| {
        serde_json::json!({
            "index": index, "name": name, "kind": "null", "in_point": 0.0, "out_point": 2.0,
            "properties": [{ "match_name": "ADBE Transform Group", "group": [
                { "match_name": "ADBE Position", "dimensions": 3, "keyframes": keys }
            ] }]
        })
    };
    let ends = |roving: Option<serde_json::Value>| {
        let mut keys = vec![key(0.0, 0.0, ("LINEAR", "BEZIER"), false)];
        keys.extend(roving);
        keys.push(key(2.0, 400.0, ("LINEAR", "LINEAR"), false));
        serde_json::Value::Array(keys)
    };
    let main = |layers: serde_json::Value| {
        let capture = serde_json::from_value(serde_json::json!({
            "items": [{ "id": 1, "kind": "comp", "name": "Main" }],
            "comps": [{ "id": 1, "name": "Main", "width": 640, "height": 360, "fps": 25.0, "duration": 2.0, "layers": layers }]
        }));
        map_capture(&capture.expect("the capture parses")).0
    };
    let x = |doc: &Document, name: &str, t: f64| {
        layer(comp(doc, "Main"), name)
            .transform
            .position_x
            .value_at(t)
    };
    let doc = main(serde_json::json!([one(1, "Whole", ends(None))]));
    let middle = x(&doc, "Whole", 1.2);
    assert!(
        x(&doc, "Whole", 0.4) < 20.0,
        "a straight end reaches a sixth of the way"
    );
    let doc = main(serde_json::json!([
        one(1, "Whole", ends(None)),
        one(
            2,
            "Roving",
            ends(Some(key(1.2, middle, ("BEZIER", "BEZIER"), true)))
        )
    ]));
    for t in [0.2, 0.7, 1.0, 1.2, 1.5, 1.9] {
        assert!(
            (x(&doc, "Whole", t) - x(&doc, "Roving", t)).abs() < 0.01,
            "at {t}"
        );
    }
}

#[test]
fn stretched_and_reversed_layers_play_the_same_animation() {
    let one = |index: u32, name: &str, stretch: f64, start: f64| {
        let ease = |speed: f64| serde_json::json!([{ "speed": speed, "influence": 60.0 }]);
        let key = |t: f64, v: serde_json::Value, side: (&str, &str), speed: (f64, f64)| {
            serde_json::json!({
                "t": start + t * stretch / 100.0, "v": v,
                "in_interp": side.0, "out_interp": side.1,
                "in_ease": ease(speed.0), "out_ease": ease(speed.1)
            })
        };
        let square = |s: f64| serde_json::json!({ "vertices": [[0.0, 0.0], [s, 0.0], [s, s]], "closed": true });
        let keys = |values: [serde_json::Value; 3], speeds: [f64; 3]| {
            let [a, b, c] = values;
            serde_json::json!([
                key(0.0, a, ("LINEAR", "BEZIER"), (0.0, speeds[0])),
                key(1.0, b, ("BEZIER", "HOLD"), (speeds[1], 0.0)),
                key(2.0, c, ("LINEAR", "LINEAR"), (0.0, speeds[2]))
            ])
        };
        serde_json::json!({
            "index": index, "name": name, "kind": "null", "stretch": stretch,
            "in_point": start, "out_point": start + 3.0 * stretch / 100.0, "start_time": start,
            "properties": [
                { "match_name": "ADBE Transform Group", "group": [
                    { "match_name": "ADBE Rotate Z", "keyframes": keys([0.0.into(), 90.0.into(), 40.0.into()], [200.0, 30.0, 0.0]) },
                    { "match_name": "ADBE Position", "dimensions": 3, "keyframes": keys(
                        [serde_json::json!([0.0, 0.0, 0.0]), serde_json::json!([300.0, 400.0, 0.0]), serde_json::json!([9.0, 9.0, 0.0])], [900.0, 100.0, 0.0]) },
                    { "match_name": "ADBE Orientation", "keyframes": keys(
                        [serde_json::json!([0.0, 0.0, 10.0]), serde_json::json!([0.0, 0.0, 50.0]), serde_json::json!([0.0, 0.0, 70.0])], [2.0, 0.5, 0.0]) }
                ] },
                { "match_name": "ADBE Mask Parade", "group": [{ "match_name": "ADBE Mask Atom", "mask": { "mode": "ADD" }, "group": [
                    { "match_name": "ADBE Mask Shape", "keyframes": keys([square(100.0), square(200.0), square(50.0)], [2.0, 0.5, 0.0]) }
                ] }] }
            ]
        })
    };
    let capture = serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Main" }],
        "comps": [{
            "id": 1, "name": "Main", "width": 640, "height": 360, "fps": 25.0, "duration": 8.0,
            "layers": [one(1, "Plain", 100.0, 0.0), one(2, "Slow", 200.0, 1.0), one(3, "Back", -100.0, 5.0)]
        }]
    }))
    .expect("the capture parses");
    let (doc, _) = map_capture(&capture);
    let at = |name: &str, t: f64| {
        let layer = layer(comp(&doc, "Main"), name);
        let turned = &layer.transform;
        let path = layer.masks[0].path_at(t);
        [
            turned.rotation.value_at(t),
            turned.position_x.value_at(t),
            turned.position_y.value_at(t),
            turned.orientation[2].value_at(t),
            path.vertices[1].pos.0 - path.vertices[0].pos.0,
        ]
    };
    for t in [0.1, 0.3, 0.5, 0.8, 1.2, 1.7] {
        let plain = at("Plain", t);
        for (name, other) in [("Slow", at("Slow", t * 2.0)), ("Back", at("Back", -t))] {
            for (a, b) in plain.iter().zip(other) {
                assert!(
                    (a - b).abs() < 1e-3,
                    "{name} at {t}: {plain:?} and {other:?}"
                );
            }
        }
    }
    let [turn, .., tilt, size] = at("Plain", 0.1);
    assert!(
        turn > 12.0 && tilt > 15.0 && size > 112.0,
        "{turn} {tilt} {size}"
    );
}

#[test]
fn shapes_keep_their_holes_dashes_roundness_and_last_key() {
    let node = |name: &str, value: serde_json::Value| serde_json::json!({ "match_name": name, "value": value });
    let group = |name: &str, group: serde_json::Value| serde_json::json!({ "match_name": name, "group": group });
    let keyed = |name: &str, first: serde_json::Value| serde_json::json!({ "match_name": name, "keyframes": [{ "t": 0.0, "v": first }] });
    let ellipse = |size: f64, direction: f64| {
        group(
            "ADBE Vector Shape - Ellipse",
            serde_json::json!([
                node("ADBE Vector Shape Direction", direction.into()),
                node("ADBE Vector Ellipse Size", serde_json::json!([size, size]))
            ]),
        )
    };
    let fill = group("ADBE Vector Graphic - Fill", serde_json::json!([]));
    let trim = |end: f64| {
        group(
            "ADBE Vector Filter - Trim",
            serde_json::json!([node("ADBE Vector Trim End", end.into())]),
        )
    };
    let merge = |mode: f64| {
        group(
            "ADBE Vector Filter - Merge",
            serde_json::json!([node("ADBE Vector Merge Type", mode.into())]),
        )
    };
    let roots = [
        serde_json::json!([ellipse(50.0, 3.0), ellipse(100.0, 1.0), fill]),
        serde_json::json!([
            group(
                "ADBE Vector Shape - Star",
                serde_json::json!([node("ADBE Vector Star Outer Roundess", 100.0.into())])
            ),
            group(
                "ADBE Vector Graphic - Stroke",
                serde_json::json!([group(
                    "ADBE Vector Stroke Dashes",
                    serde_json::json!([node("ADBE Vector Stroke Dash 1", 20.0.into())])
                )])
            )
        ]),
        serde_json::json!([
            group(
                "ADBE Vector Shape - Ellipse",
                serde_json::json!([{ "match_name": "ADBE Vector Ellipse Size", "keyframes": [
                    { "t": 0.0, "v": [0.0, 0.0], "in_interp": "LINEAR", "out_interp": "LINEAR" },
                    { "t": 0.1, "v": [100.0, 100.0], "in_interp": "LINEAR", "out_interp": "LINEAR" }
                ] }])
            ),
            fill
        ]),
        serde_json::json!([
            ellipse(100.0, 1.0),
            group(
                "ADBE Vector Graphic - G-Fill",
                serde_json::json!([
                    keyed("ADBE Vector Grad Type", 2.0.into()),
                    keyed("ADBE Vector Grad Start Pt", serde_json::json!([10.0, 20.0])),
                    keyed("ADBE Vector Grad End Pt", serde_json::json!([30.0, 40.0])),
                    keyed(
                        "ADBE Vector Grad Colors",
                        serde_json::json!({
                            "colours": [[0.0, 1.0, 0.0, 0.0], [1.0, 0.0, 0.0, 1.0]],
                            "middles": [[0.0, 0.25]]
                        })
                    )
                ])
            )
        ]),
        serde_json::json!([
            ellipse(50.0, 1.0),
            ellipse(100.0, 1.0),
            group(
                "ADBE Vector Graphic - Fill",
                serde_json::json!([node("ADBE Vector Fill Opacity", 50.0.into())])
            )
        ]),
        serde_json::json!([ellipse(100.0, 1.0), fill, trim(40.0), trim(50.0)]),
        serde_json::json!([
            ellipse(50.0, 3.0),
            ellipse(100.0, 1.0),
            merge(1.0),
            merge(4.0),
            fill
        ]),
        serde_json::json!([
            ellipse(100.0, 1.0),
            ellipse(50.0, 1.0),
            merge(3.0),
            merge(4.0),
            fill
        ]),
    ];
    let layers: Vec<serde_json::Value> = roots
        .iter()
        .enumerate()
        .map(|(i, root)| {
            serde_json::json!({
                "index": i + 1, "name": i.to_string(), "kind": "shape", "in_point": 0.0, "out_point": 4.0,
                "properties": [{ "match_name": "ADBE Root Vectors Group", "group": root }]
            })
        })
        .collect();
    let capture = serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Main" }],
        "comps": [{ "id": 1, "width": 1920, "height": 1080, "fps": 25.0, "duration": 4.0, "layers": layers }]
    }))
    .expect("the capture parses");
    let (doc, _) = map_capture(&capture);
    let art = |name: &str| {
        let LayerKind::Shape { contents } = &layer(comp(&doc, "Main"), name).kind else {
            panic!("a shape layer");
        };
        lumit_core::shape::modifier::items(contents)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>()
    };
    let ring = art("0");
    assert_eq!(
        ring.iter().map(|i| i.combine).collect::<Vec<_>>(),
        [0, 2],
        "the small one is cut from the large one"
    );
    for merged in ["6", "7"] {
        let modes = art(merged).iter().map(|i| i.combine).collect::<Vec<_>>();
        assert_eq!(modes, [0, 2], "merged {merged} keeps its hole");
    }
    let faded = art("4");
    assert_eq!(faded.iter().map(|i| i.combine).collect::<Vec<_>>(), [0, 1]);
    let LayerKind::Shape { contents } = &layer(comp(&doc, "Main"), "5").kind else {
        panic!("a shape layer");
    };
    let ends: Vec<f64> = contents
        .iter()
        .filter_map(|entry| match entry {
            ShapeEntry::Modifier(m) => match &m.kind {
                ModifierKind::Trim(trim) => Some(trim.end.value_at(0.0)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(ends, [40.0, 50.0]);
    let star = &art("1")[0];
    assert_eq!(star.dashes.len(), 2);
    assert!(star.dashes.iter().all(|d| d.value_at(0.0) == 20.0));
    let reach = star.path.vertices[0].tan_out.0;
    assert!(
        (reach - 55.228_474_98 * (std::f64::consts::PI / 5.0).sin()).abs() < 1e-9,
        "{reach}"
    );
    let grown = &art("2")[0];
    let last = &grown.path_keys.last().expect("sampled").path;
    let top = last.vertices.iter().map(|v| v.pos.1).fold(0.0, f64::min);
    assert!((top + 50.0).abs() < 1e-9, "{top}");
    let shaded = &art("3")[0];
    let points = [
        &shaded.gradient_start_x,
        &shaded.gradient_start_y,
        &shaded.gradient_end_x,
        &shaded.gradient_end_y,
    ];
    assert_eq!(points.map(|p| p.value_at(0.0)), [10.0, 20.0, 30.0, 40.0]);
    let first = shaded.fill.as_ref().expect("a gradient");
    assert_eq!(
        first.each_ref().map(|c| c.value_at(0.0)),
        [1.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(shaded.gradient, 2);
    assert_eq!(shaded.gradient_midpoints, [25.0, 50.0]);
}

#[test]
fn a_repeater_in_a_turned_group_and_a_late_layers_marker_land_in_place() {
    let node = |name: &str, value: serde_json::Value| serde_json::json!({ "match_name": name, "value": value });
    let group = |name: &str, inside: serde_json::Value| serde_json::json!({ "match_name": name, "group": inside });
    let fill = group("ADBE Vector Graphic - Fill", serde_json::json!([]));
    let repeater = group(
        "ADBE Vector Filter - Repeater",
        serde_json::json!([group(
            "ADBE Vector Repeater Transform",
            serde_json::json!([
                node("ADBE Vector Repeater Anchor", serde_json::json!([5.0, 0.0])),
                node(
                    "ADBE Vector Repeater Position",
                    serde_json::json!([10.0, 0.0])
                )
            ])
        )]),
    );
    let trim = group(
        "ADBE Vector Filter - Trim",
        serde_json::json!([node("ADBE Vector Trim End", 40.0.into())]),
    );
    for fill_first in [true, false] {
        let art = group(
            "ADBE Vector Group",
            serde_json::json!([
                group(
                    "ADBE Vectors Group",
                    serde_json::json!([
                        group("ADBE Vector Shape - Rect", serde_json::json!([])),
                        if fill_first { &fill } else { &repeater },
                        if fill_first { &repeater } else { &fill },
                    ])
                ),
                group(
                    "ADBE Vector Transform Group",
                    serde_json::json!([
                        node("ADBE Vector Position", serde_json::json!([100.0, 50.0])),
                        node("ADBE Vector Scale", serde_json::json!([200.0, 200.0])),
                        node("ADBE Vector Rotation", 90.0.into()),
                        {
                            "match_name": "ADBE Vector Group Opacity",
                            "keyframes": [
                                { "t": 1.0, "v": 0.0, "in_interp": "LINEAR", "out_interp": "LINEAR" },
                                { "t": 2.0, "v": 100.0, "in_interp": "LINEAR", "out_interp": "LINEAR" }
                            ]
                        }
                    ])
                )
            ]),
        );
        let capture: lumit_import::capture::Capture = serde_json::from_value(serde_json::json!({
            "items": [{ "id": 1, "kind": "comp", "name": "Shapes" }],
            "comps": [{
                "id": 1, "width": 1920, "height": 1080, "fps": 25.0, "duration": 4.0,
                "layers": [{
                    "index": 1, "name": "Row", "kind": "shape",
                    "in_point": 1.0, "out_point": 4.0, "start_time": 1.0,
                    "markers": [{ "t": 3.0, "comment": "here" }],
                    "properties": [group("ADBE Root Vectors Group", serde_json::json!([art, trim]))]
                }]
            }]
        }))
        .unwrap();
        let (doc, _) = map_capture(&capture);
        let row = layer(comp(&doc, "Shapes"), "Row");
        assert_eq!(row.markers[0].time.0, Rational::new(2, 1).unwrap());
        let LayerKind::Shape { contents } = &row.kind else {
            panic!("a shape layer");
        };
        let [ShapeEntry::Item(item), ShapeEntry::Modifier(cut), ShapeEntry::Modifier(copies)] =
            contents.as_slice()
        else {
            panic!("one shape, cut and then repeated: {contents:?}");
        };
        let faded = [0.0, 0.5, 1.0].map(|t| item.opacity.value_at(t));
        assert_eq!(faded, [0.0, 50.0, 100.0]);
        let (ModifierKind::Trim(cut), ModifierKind::Repeat(copies)) = (&cut.kind, &copies.kind)
        else {
            panic!("a trim and a repeater");
        };
        assert_eq!(cut.end.value_at(0.0), 40.0);
        let at = [
            &copies.anchor_x,
            &copies.anchor_y,
            &copies.position_x,
            &copies.position_y,
        ]
        .map(|p| p.value_at(0.0));
        for (got, want) in at.into_iter().zip([100.0, 60.0, 0.0, 20.0]) {
            assert!((got - want).abs() < 1e-9, "{at:?}");
        }
    }
}

#[test]
fn expressions_with_nowhere_to_go_are_reported_and_adjustment_layers_keep_their_reach() {
    let node = |name: &str, value: serde_json::Value| serde_json::json!({ "match_name": name, "value": value });
    let group = |name: &str, inside: serde_json::Value| serde_json::json!({ "match_name": name, "group": inside });
    let written = |name: &str, value: serde_json::Value, text: &str| {
        serde_json::json!({
            "match_name": name, "value": value, "expression": text, "expression_enabled": true
        })
    };
    let point = |x: f64, y: f64| serde_json::json!([x, y]);
    let art = group(
        "ADBE Vector Group",
        serde_json::json!([group(
            "ADBE Vectors Group",
            serde_json::json!([
                group(
                    "ADBE Vector Shape - Rect",
                    serde_json::json!([written(
                        "ADBE Vector Rect Size",
                        point(200.0, 100.0),
                        "[time * 10, 100]"
                    )])
                ),
                group(
                    "ADBE Vector Graphic - Fill",
                    serde_json::json!([written("ADBE Vector Fill Opacity", 100.0.into(), "time")])
                ),
            ])
        )]),
    );
    let place = |anchor: serde_json::Value| {
        group(
            "ADBE Transform Group",
            serde_json::json!([anchor, node("ADBE Position", point(960.0, 540.0))]),
        )
    };
    let ticks = serde_json::json!({
        "match_name": "Pseudo/12-0001", "name": "Show", "value_type": "float", "control": "checkbox",
        "keyframes": [
            { "t": 0.0, "v": 0.0, "in_interp": "HOLD", "out_interp": "HOLD" },
            { "t": 1.0, "v": 1.0, "in_interp": "HOLD", "out_interp": "HOLD" }
        ]
    });
    let tint = serde_json::json!({
        "match_name": "Pseudo/12-0003", "name": "Tint", "value_type": "colour", "value": [0.5, 0.5, 0.5, 1.0]
    });
    let at = serde_json::json!({
        "match_name": "Pseudo/12-0002", "name": "Spot", "value_type": "point3", "value": [1.0, 2.0, 3.0]
    });
    let capture: lumit_import::capture::Capture = serde_json::from_value(serde_json::json!({
        "items": [
            { "id": 1, "kind": "comp", "name": "Main" },
            { "id": 2, "kind": "solid", "name": "Grade", "width": 960, "height": 270 }
        ],
        "comps": [{
            "id": 1, "width": 1920, "height": 1080, "fps": 25.0, "duration": 4.0,
            "layers": [
                {
                    "index": 1, "name": "Bar", "kind": "shape", "in_point": 0.0, "out_point": 4.0,
                    "switches": { "adjustment": true },
                    "properties": [
                        group("ADBE Root Vectors Group", serde_json::json!([art])),
                        place(written("ADBE Anchor Point", point(0.0, 0.0), "wiggle(1, 5)"))
                    ]
                },
                {
                    "index": 2, "name": "Grade", "kind": "adjustment", "source_id": 2,
                    "in_point": 0.0, "out_point": 4.0,
                    "properties": [
                        place(node("ADBE Anchor Point", point(480.0, 135.0))),
                        group(
                            "ADBE Effect Parade",
                            serde_json::json!([{ "match_name": "Pseudo/12", "name": "Rig", "group": [ticks, tint, at] }])
                        )
                    ]
                }
            ]
        }]
    }))
    .unwrap();
    let (doc, report) = map_capture(&capture);
    let (bar, grade) = (
        layer(comp(&doc, "Main"), "Bar"),
        layer(comp(&doc, "Main"), "Grade"),
    );
    assert!(bar.is_adjustment());
    let still = |p: &lumit_core::anim::Property| (p.value_at(0.0) * 1e6).round() / 1e6;
    let tr = &grade.transform;
    assert_eq!((still(&tr.scale_x), still(&tr.scale_y)), (50.0, 25.0));
    assert_eq!((still(&tr.anchor_x), still(&tr.anchor_y)), (960.0, 540.0));

    let said = |f: &dyn Fn(&Reason) -> bool| report.rows.iter().filter(|r| f(&r.reason)).count();
    assert_eq!(
        said(
            &|r| matches!(r, Reason::ShapeOperatorNotCarried { name } if name == "The expression")
        ),
        1
    );
    assert_eq!(said(&|r| matches!(r, Reason::ShapePaintKeptStill)), 1);
    assert_eq!(
        said(&|r| matches!(r, Reason::ExpressionOrigin { x, y } if (*x, *y) == (100.0, 50.0))),
        1
    );
    assert_eq!(
        said(&|r| matches!(r, Reason::EffectParamApproximated { param, .. } if param == "Show")),
        1
    );
    let controls = lumit_core::fx::effects::custom_controls::controls_of(&grade.effects[0]);
    assert_eq!(controls.last().unwrap().default[0], 3.0);
    assert!(
        (controls[1].default[0] - 0.214).abs() < 1e-3,
        "scene-linear"
    );
}
