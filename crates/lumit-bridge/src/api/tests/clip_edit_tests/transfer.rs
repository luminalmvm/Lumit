use super::*;
use crate::api::cut::fold::BridgeFoldIssue;
use crate::api::cut::selection::{BridgeClipCurve, BridgeSelectionEdit as Edit};
use crate::api::effect::BridgeBezierSide;
use crate::api::layer::{BridgeSpan, BridgeTransformProp};
use lumit_core::sequence::ClipSource;
use lumit_core::time::Rational;
use lumit_render::headless::{AudioJobsBuilder, HeadlessRenderer};

type Checked<T> = Result<T, Box<dyn std::error::Error>>;

fn mix(host: &CompositionReference) -> Checked<Vec<f32>> {
    let doc = host.document()?;
    let comp = doc.comp(host.id()).ok_or("missing composition")?;
    let jobs = AudioJobsBuilder::new().audio_jobs(&doc, comp);
    Ok(lumit_render::mix::mixdown::mixdown(
        &doc,
        comp,
        jobs,
        48000,
        comp.duration.0.to_f64(),
        true,
        None,
        &mut |_| {},
    ))
}

fn frames(host: &CompositionReference, renderer: &mut HeadlessRenderer) -> Checked<Vec<Vec<u8>>> {
    let doc = host.document()?;
    [34, 152, 165, 170, 179, 194, 212]
        .into_iter()
        .map(|frame| Ok(renderer.render_rgba(&doc, host.id(), frame, 1.0)?.0))
        .collect()
}

#[test]
fn independent_bumper_lifts_animated_words_at_double_speed_without_changing_the_programme(
) -> Checked<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("cue.wav");
    std::fs::write(&path, click_wav())?;
    let project = LumitBridgeState::new_project(None)?;
    let settings = |fps, width, height, seconds| BridgeCompSettings {
        width,
        height,
        fps_num: fps,
        fps_den: 1,
        duration: BridgeRational {
            num: seconds,
            den: 1,
        },
        ..BridgeCompSettings::defaults()
    };
    let source = project.new_composition("Bumper".into(), Some(settings(24, 480, 270, 4)))?;
    let dialogue = project.import_footage(path.to_string_lossy().into_owned())?;
    source.add_audio_layer(&dialogue, None)?;
    let title = source
        .create_artwork(
            BridgeArtwork::Title {
                name: "Live".into(),
            },
            None,
        )?
        .content;
    title.set_span(BridgeSpan {
        start_offset: source.time_of_frame(0)?,
        in_point: source.time_of_frame(12)?,
        out_point: source.time_of_frame(84)?,
    })?;
    let mut keys = Vec::new();
    for (frame, value) in [(12, 208.0), (48, 260.0), (84, 232.0)] {
        let handle = BridgeSideInterp::Bezier(BridgeBezierSide {
            speed: 11.0,
            influence: 0.3,
        });
        keys.push(BridgeKeyframe {
            time: source.time_of_frame(frame)?,
            value,
            interp_in: handle,
            interp_out: handle,
        });
    }
    title.set_transform(
        BridgeTransformProp::PositionX,
        BridgeScalar::Keyframed(keys),
    )?;
    title.set_transform(
        BridgeTransformProp::Ambient,
        BridgeScalar::Keyframed(vec![
            BridgeKeyframe {
                time: source.time_of_frame(12)?,
                value: 10.0,
                interp_in: BridgeSideInterp::Linear,
                interp_out: BridgeSideInterp::Linear,
            },
            BridgeKeyframe {
                time: source.time_of_frame(84)?,
                value: 90.0,
                interp_in: BridgeSideInterp::Linear,
                interp_out: BridgeSideInterp::Linear,
            },
        ]),
    )?;
    let mut cue = lumit_core::markers::Marker::user(uuid::Uuid::now_v7(), Rational::new(2, 1)?);
    cue.duration = Some(Rational::new(1, 2)?);
    title.commit(lumit_core::ops::Op::SetLayerMarkers {
        comp: source.id(),
        layer: title.id(),
        markers: vec![cue],
    })?;
    let host = project.new_composition("Programme".into(), Some(settings(30, 400, 240, 12)))?;
    assert_eq!(
        host.cut_place_comp(None, &source, 0)?,
        BridgeCutResult::Done
    );
    let picture = host.get_layers()?[0].clone();
    assert_eq!(
        host.cut_place_comp(Some(picture.clone()), &source, 150)?,
        BridgeCutResult::Done
    );
    let second = picture.get_clips()?[1].id;
    let original = source
        .document()?
        .comp(source.id())
        .ok_or("source")?
        .clone();
    assert_eq!(
        host.edit_selection(Edit::MakeIndependent { clip: second }, None)?
            .result,
        BridgeCutResult::Done
    );
    let ClipSource::Comp(child) = row_clips(&picture)[1].source else {
        return Err("independent shot did not have a source".into());
    };
    assert_ne!(child, source.id());
    let shot = CompositionReference::new(host.project_id(), child);
    let words = shot
        .get_layers()?
        .into_iter()
        .find(|l| l.get_text().ok().flatten().is_some())
        .ok_or("independent title")?;
    let sound = host.get_layers()?[1].clone();
    assert_eq!(
        host.cut_trim(second, 156, 270, false, false, false, None)?,
        BridgeCutResult::Done
    );
    let speed = Edit::Speed {
        clips: vec![second],
        linked: true,
        percent: 200.0,
        keep_direction: true,
    };
    assert_eq!(
        host.edit_selection(speed, None)?.result,
        BridgeCutResult::Done
    );
    let before = words.item()?;
    let host_picture = row_clips(&picture)[1].clone();
    let host_sound = row_clips(&sound)[1].clone();
    assert_ne!(host_picture.place_start, host_sound.place_start);
    let audio = mix(&host)?;
    assert!(audio[5 * 48000 * 2..].iter().any(|v| v.abs() > 0.01));
    let mut renderer = HeadlessRenderer::new().ok();
    let original_pixels = renderer.as_mut().map(|r| frames(&host, r)).transpose()?;
    let move_title = |into, frame| {
        host.cut_move_across_composition(second, vec![], Some(vec![words.id()]), into, true, frame)
    };
    let rev = host.document_revision()?;
    let lifted = move_title(false, 48)?;
    assert_eq!(lifted.result, BridgeCutResult::Done, "{:?}", lifted.issue);
    assert_eq!(host.document_revision()?, rev + 1);
    let raised = LayerReference::new(host.project_id(), host.id(), words.id()).item()?;
    let clock = lumit_core::sequence::transfer::Clock::of(&host_picture)
        .ok_or("picture")?
        .inverse()
        .ok_or("invertible")?;
    assert_eq!(clock.map(before.in_point.0), Some(raised.in_point.0));
    assert_eq!(clock.map(before.out_point.0), Some(raised.out_point.0));
    assert_eq!(raised.id, before.id);
    let at = clock.map(Rational::new(2, 1)?).ok_or("two seconds")?;
    let cue = raised.markers.first().ok_or("moved cue")?;
    assert_eq!(raised.start_offset.0.checked_add(cue.time.0)?, at);
    assert_eq!(cue.duration, Some(Rational::new(1, 4)?));
    assert_eq!(
        lifted.frame,
        Some(
            host.document()?
                .comp(host.id())
                .ok_or("host")?
                .frame_rate
                .frame_at(lumit_core::time::CompTime(at))
        )
    );
    assert_eq!(host_picture.source_at(at), host_sound.source_at(at));
    for n in 12..84 {
        let t = f64::from(n) / 24.0;
        let inside = before.transform.position_x.value_at(t);
        let outside = raised.transform.position_x.value_at(t * 0.5);
        let transform = picture.item()?.transform;
        let placed = &host_picture.placement.as_ref().ok_or("placed")?.transform;
        let shift = [&transform, placed]
            .map(|t| t.position_x.value_at(0.0) - t.anchor_x.value_at(0.0))
            .iter()
            .sum::<f64>();
        assert!((outside - inside - shift).abs() < 1e-6);
        let ambient = before.transform.material.ambient.value_at(t);
        let lifted = raised.transform.material.ambient.value_at(t * 0.5);
        assert!((ambient - lifted).abs() < 1e-6);
    }
    if let (Some(renderer), Some(prior)) = (&mut renderer, original_pixels) {
        let after = frames(&host, renderer)?;
        assert!(prior[2] != prior[4], "title must actually be visible");
        for (old, new) in prior.iter().zip(after) {
            assert_eq!(old.len(), new.len());
            assert!(old.iter().zip(new).all(|(a, b)| a.abs_diff(b) <= 1));
        }
    }
    assert_eq!(mix(&host)?, audio);
    assert_eq!(row_clips(&sound)[1], host_sound);
    let path = dir.path().join("lifted.lum");
    project.save(path.to_string_lossy().into_owned())?;
    let (saved, _) = lumit_project::open(&path)?;
    assert_eq!(saved.comp(source.id()), Some(&original));
    assert!(saved
        .comp(host.id())
        .ok_or("host")?
        .layers
        .contains(&raised));
    assert_eq!(
        move_title(true, lifted.frame.ok_or("returned frame")?)?.issue,
        None
    );
    assert_eq!(words.item()?, before);
    project.undo()?;
    assert!(words.item().is_err());
    project.undo()?;
    assert_eq!(words.item()?, before);
    project.redo()?;
    assert!(words.item().is_err());
    assert_eq!(source.document()?.comp(source.id()), Some(&original));
    Ok(())
}

#[test]
fn an_ambiguous_visit_never_detaches_a_title_or_loses_its_keys() -> Checked<()> {
    let project = LumitBridgeState::new_project(None)?;
    let shot = project.new_composition("Shot".into(), None)?;
    let title = shot
        .create_artwork(
            BridgeArtwork::Title {
                name: "Once".into(),
            },
            None,
        )?
        .content;
    let host = project.new_composition("Programme".into(), None)?;
    host.cut_place_comp(None, &shot, 0)?;
    let placed = host.get_layers()?[0].get_clips()?[0].id;
    for values in [[0., 1., 1., 3.], [0., 1., 0., 3.]] {
        let mut keys = Vec::new();
        for (frame, value) in [0, 30, 60, 90].into_iter().zip(values) {
            keys.push(BridgeKeyframe {
                time: host.time_of_frame(frame)?,
                value,
                interp_in: BridgeSideInterp::Linear,
                interp_out: BridgeSideInterp::Linear,
            });
        }
        let edit = Edit::Curves {
            curves: vec![BridgeClipCurve {
                clip: placed,
                value: BridgeScalar::Keyframed(keys),
            }],
            linked: true,
        };
        assert_eq!(
            host.edit_selection(edit, None)?.result,
            BridgeCutResult::Done
        );
        let revision = host.document_revision()?;
        let denied = host.cut_move_across_composition(
            placed,
            vec![],
            Some(vec![title.id()]),
            false,
            false,
            15,
        )?;
        assert_eq!(denied.issue, Some(BridgeFoldIssue::OccurrenceTiming));
        assert_eq!(host.document_revision()?, revision);
        assert_eq!(title.get_text()?.ok_or("text")?.text, "Once");
        project.undo()?;
    }
    Ok(())
}

#[test]
fn moving_a_voice_keeps_one_live_send_in_the_parent_mix() -> Checked<()> {
    move_voice_with_send(false)?;
    move_voice_with_send(true)
}

fn move_voice_with_send(combined: bool) -> Checked<()> {
    use crate::api::routes::BridgeSend;
    use lumit_core::ops::Op;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("cue.wav");
    std::fs::write(&path, click_wav())?;
    let project = LumitBridgeState::new_project(None)?;
    let source = project.new_composition("Shot".into(), None)?;
    let file = project.import_footage(path.to_string_lossy().into_owned())?;
    source.add_audio_layer(&file, None)?;
    let voice = source.get_layers()?[0].clone();
    if combined {
        let mut native = voice.item()?;
        native.audio_only = false;
        voice.commit(Op::Batch {
            ops: vec![
                Op::RemoveLayer {
                    comp: source.id(),
                    layer: native.id,
                },
                Op::AddLayer {
                    comp: source.id(),
                    index: 0,
                    layer: Box::new(native),
                },
            ],
        })?;
    }
    let cue = voice.get_clips()?[0].id;
    let host = project.new_composition("Programme".into(), None)?;
    host.cut_place_comp(None, &source, 0)?;
    let placed = host.get_layers()?;
    let occurrence = placed[0].get_clips()?[0].id;
    let bus = host.add_bus_layer(None)?;
    let send = |pre| BridgeSend {
        bus: bus.id(),
        level: BridgeScalar::Static(-6.),
        pre,
        muted: false,
    };
    let lift = |into| host.cut_move_across_composition(occurrence, vec![cue], None, into, true, 4);
    placed[1].set_audio_routes(None, vec![send(true)])?;
    let revision = host.document_revision()?;
    assert_eq!(lift(false)?.issue, Some(BridgeFoldIssue::SoundRouting));
    assert_eq!(host.document_revision()?, revision);
    placed[1].set_audio_routes(None, vec![send(false)])?;
    let before = mix(&host)?;
    assert!(before.iter().any(|v| v.abs() > 0.1));
    assert_eq!(lift(false)?.issue, None);
    let raised = LayerReference::new(host.project_id(), host.id(), voice.id());
    assert_eq!(raised.item()?.audio_routes, placed[1].item()?.audio_routes);
    assert_eq!(mix(&host)?, before);
    assert_eq!(lift(true)?.issue, None);
    assert!(voice.item()?.audio_routes.is_master());
    assert_eq!(mix(&host)?, before);
    project.undo()?;
    assert_eq!(raised.item()?.audio_routes.sends[0].bus, bus.id());
    project.undo()?;
    assert!(voice.item()?.audio_routes.is_master());
    Ok(())
}

#[test]
fn an_unpacked_composition_keeps_its_groups_and_their_speed() -> Checked<()> {
    use crate::api::cut::fold::decompose::BridgeUnpack;
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::group::{retime::GroupClocks, LayerGroup};
    use lumit_core::ops::Op;
    let dir = tempfile::tempdir()?;
    let project = LumitBridgeState::new_project(None)?;
    let source = project.new_composition("Scene".into(), None)?;
    for _ in 0..4 {
        source.add_solid_layer(None)?;
    }
    let ids: Vec<_> = source.get_layers()?.iter().map(|l| l.id()).collect();
    let key = |secs: i64, value: f64| Keyframe {
        time: Rational::new(secs, 1).unwrap_or(Rational::ZERO),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let ramp = |a, b| Property {
        animation: Animation::Keyframed(vec![key(0, a), key(4, b)]),
        ..Property::zero()
    };
    let mut blur = lumit_core::fx::builtins::instantiate("blur").ok_or("blur")?;
    blur.params[0].value = lumit_core::model::EffectValue::Float(ramp(0.0, 40.0));
    let group = |name: &str, members: &[uuid::Uuid], retime, effects| LayerGroup {
        id: uuid::Uuid::now_v7(),
        name: name.into(),
        label: 0,
        position: None,
        pass_through: false,
        retime,
        members: members.to_vec(),
        effects,
    };
    let inner = group("Inner", &ids[2..3], None, vec![blur]);
    let mut outer = group("Outer", &ids[1..2], Some(ramp(0.0, 2.0)), vec![]);
    outer.members.push(inner.id);
    for group in [inner, outer] {
        source.get_layers()?[0].commit(Op::GroupLayers {
            comp: source.id(),
            index: 0,
            group: Box::new(group),
        })?;
    }
    let path = dir.path().join("scene.lumt").to_string_lossy().into_owned();
    source.save_library_asset(
        path.clone(),
        "Scene".into(),
        vec![],
        ids[1..].to_vec(),
        true,
    )?;
    let was = source
        .document()?
        .comp(source.id())
        .ok_or("source")?
        .clone();

    let host = project.new_composition("Edit".into(), None)?;
    host.add_solid_layer(None)?;
    host.add_solid_layer(None)?;
    let frame = 30;
    let by = host.document()?.comp(host.id()).ok_or("host")?.frame_rate;
    let by = by.time_of_frame(frame)?.0;
    let whole = BridgeUnpack::Project {
        composition: source.id(),
        frame,
        track: None,
    };
    let saved = BridgeUnpack::Library {
        path,
        frame,
        track: None,
    };
    for (action, kept) in [(whole, 0..4), (saved, 1..4)] {
        let layers = &was.layers[kept];
        assert_eq!(host.unpack_composition(action)?, BridgeCutResult::Done);
        let now = host.document()?.comp(host.id()).ok_or("host")?.clone();
        let at = now.layers.len() - layers.len() - 1;
        let (old, new) = (GroupClocks::new(&was), GroupClocks::new(&now));
        for (a, b) in layers.iter().zip(&now.layers[at..]) {
            assert_eq!(a.name, b.name);
            for t in [0.0, 1.0, 3.0] {
                let shown = new.local_time(b, t + by.to_f64());
                assert!((old.local_time(a, t) - shown).abs() < 1e-6);
            }
        }
        let blurred = now
            .groups
            .iter()
            .find(|g| g.name == "Inner")
            .ok_or("inner")?;
        assert_eq!(blurred.members, [now.layers[at + layers.len() - 2].id]);
        let lumit_core::model::EffectValue::Float(radius) = &blurred.effects[0].params[0].value
        else {
            return Err("radius".into());
        };
        assert!((radius.value_at(1.0 + by.to_f64()) - 10.0).abs() < 1e-6);
        project.undo()?;
    }
    Ok(())
}

#[test]
fn layers_split_together_stay_in_their_group() -> Checked<()> {
    let project = LumitBridgeState::new_project(None)?;
    let comp = project.new_composition("Scene".into(), None)?;
    for _ in 0..3 {
        comp.add_solid_layer(None)?;
    }
    let layers = comp.get_layers()?;
    comp.group_layers(layers[..2].iter().map(|l| l.id()).collect(), "Pair".into())?;
    let tails = comp.split_timeline_layers(layers.clone(), 10)?;
    assert_eq!(tails.len(), 3);
    let doc = comp.document()?;
    let now = doc.comp(comp.id()).ok_or("comp")?;
    let order: Vec<_> = tails
        .iter()
        .zip(&layers)
        .flat_map(|(a, b)| [a, b])
        .collect();
    assert!(now
        .layers
        .iter()
        .map(|l| l.id)
        .eq(order.iter().map(|l| l.id())));
    assert_eq!(now.groups[0].members.len(), 4);
    Ok(())
}
