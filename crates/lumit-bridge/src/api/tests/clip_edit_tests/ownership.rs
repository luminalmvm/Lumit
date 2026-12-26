use super::*;

#[test]
#[cfg(feature = "media")]
fn independent_nested_sound_follows_only_its_picture_through_a_split(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::layer::BridgeLayerSwitch;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("cue.wav");
    std::fs::write(&path, click_wav())?;
    let project = LumitBridgeState::new_project(None)?;
    let source = project.new_composition("Bumper".into(), None)?;
    let dialogue = project.import_footage(path.to_string_lossy().into_owned())?;
    source.add_audio_layer(&dialogue, None)?;
    let voice = source.get_layers()?[0].clone();
    let cue = voice.get_clips()?[0].id;
    source.create_artwork(
        BridgeArtwork::Title {
            name: "Original".into(),
        },
        None,
    )?;
    let edit = project.new_composition("Programme".into(), None)?;
    let at = edit.document_revision()?;
    let placed = edit.place_items(
        vec![
            ItemReference::Composition(source.clone()),
            ItemReference::Footage(dialogue.clone()),
        ],
        crate::api::place::BridgeLayerPlacement {
            start_frame: Some(12),
            position: Some((41.0, 65.0)),
            ..Default::default()
        },
    )?;
    assert_eq!(edit.document_revision()?, at + 1);
    assert_eq!(placed.len(), 3);
    for layer in &placed {
        assert_eq!(layer.get_info()?.in_frame, 12);
    }
    let picture = placed[0].item()?;
    let sound = placed[1].item()?;
    assert_eq!(picture.transform.position_x.value_at(0.0), 41.0);
    assert_ne!(picture.transform.position_x, sound.transform.position_x);
    assert_eq!(row_frames(&placed[0]), row_frames(&placed[1]));
    assert_eq!(placed[0].get_clips()?[0].start_frame, 12);
    assert_eq!(placed[1].get_clips()?[0].start_frame, 12);
    project.undo()?;
    assert!(edit.get_layers()?.is_empty());
    project.redo()?;
    assert_eq!(edit.get_layers()?, placed);
    project.undo()?;
    assert_eq!(
        edit.cut_place_comp(None, &source, 0)?,
        BridgeCutResult::Done
    );
    assert_eq!(source.composition_use_count()?, 1);
    let rows = edit.get_layers()?;
    assert_eq!(rows.len(), 2);
    let (picture, sound) = (rows[0].clone(), rows[1].clone());
    let first = row_clips(&picture)[0].id;
    let title = edit
        .create_artwork(
            BridgeArtwork::Title {
                name: "Overlay".into(),
            },
            Some(BridgeArtworkSpan {
                target: None,
                start_frame: 2,
                end_frame: Some(12),
            }),
        )?
        .clip
        .ok_or("no title")?;
    let moved = edit.cut_move_across_composition(first, vec![title], None, true, true, 5)?;
    assert_eq!(moved.result, BridgeCutResult::Done, "{:?}", moved.issue);
    project.undo()?;
    let mate = sound.get_clips()?[0].id;
    let shift = |into| edit.cut_move_across_composition(mate, vec![cue], None, into, true, 3);
    sound.set_clip_gain(mate, -6.0)?;
    let revision = edit.document_revision()?;
    assert_eq!(
        shift(false)?.issue,
        Some(crate::api::cut::fold::BridgeFoldIssue::PlacementEffects)
    );
    assert_eq!(edit.document_revision()?, revision);
    project.undo()?;
    sound.set_switch(BridgeLayerSwitch::Locked, true)?;
    assert_eq!(shift(false)?.result, BridgeCutResult::Locked);
    project.undo()?;
    let out = shift(false)?;
    assert_eq!(out.result, BridgeCutResult::Done, "{:?}", out.issue);
    assert!(voice.item().is_err());
    let raised = crate::api::layer::LayerReference::new(edit.project_id(), edit.id(), voice.id());
    assert_eq!(raised.get_clips()?[0].id, cue);
    let back = shift(true)?;
    assert_eq!(back.result, BridgeCutResult::Done, "{:?}", back.issue);
    assert_eq!(voice.get_clips()?[0].id, cue);
    project.undo()?;
    project.undo()?;
    assert_eq!(voice.get_clips()?[0].id, cue);
    use crate::api::cut::selection::BridgeSelectionEdit;
    let split = edit.edit_selection(
        BridgeSelectionEdit::Razor {
            layers: vec![picture.clone()],
            at_frame: 20,
            linked: true,
        },
        None,
    )?;
    assert_eq!(split.result, BridgeCutResult::Done);
    assert_eq!(split.revision, Some(edit.document_revision()?));
    for track in [&picture, &sound] {
        let span = split
            .ranges
            .iter()
            .find(|r| r.layer == Some(track.id()))
            .ok_or("split range")?;
        assert_eq!(span.splice, Some((0, 1, 2)));
        assert_eq!(span.before, span.after);
        for piece in track.get_clips()? {
            assert!(split.copies.iter().any(|entry| entry.copy == piece.id));
        }
    }
    assert_eq!(source.composition_use_count()?, 2);
    let before = (row_clips(&picture), row_clips(&sound));
    let right = before.0[1].id;
    let stretch = |frames, from_start| BridgeSelectionEdit::Stretch {
        clips: vec![right],
        frames,
        from_start,
        ripple: false,
        linked: true,
    };
    let speed = || BridgeSelectionEdit::Speed {
        clips: vec![right],
        linked: true,
        percent: 200.0,
        keep_direction: true,
    };
    let revision = edit.document_revision()?;
    sound.set_switch(BridgeLayerSwitch::Locked, true)?;
    assert_eq!(
        edit.edit_selection(speed(), Some(revision))?.result,
        BridgeCutResult::Stale
    );
    assert_eq!(
        edit.edit_selection(speed(), None)?.result,
        BridgeCutResult::Locked
    );
    assert_eq!(
        edit.edit_selection(stretch(100, false), None)?.result,
        BridgeCutResult::Locked
    );
    assert_eq!(
        edit.edit_selection(
            BridgeSelectionEdit::Group {
                clips: vec![right, before.1[1].id],
                join: true
            },
            None
        )?
        .result,
        BridgeCutResult::Locked
    );
    let separate =
        || edit.edit_selection(BridgeSelectionEdit::MakeIndependent { clip: right }, None);
    let denied = separate()?;
    assert_eq!(denied.result, BridgeCutResult::Locked);
    assert_eq!(denied.locked_layer, Some(sound.id()));
    assert!(denied.revision.is_none() && denied.ranges.is_empty() && denied.artwork.is_none());
    assert_eq!(before, (row_clips(&picture), row_clips(&sound)));
    let locked_at = edit.document_revision()?;
    let old_model = edit.get_model()?;
    sound.set_switch(BridgeLayerSwitch::Locked, false)?;
    let unlocked = edit.read_timeline(Some(locked_at), None)?;
    let rows = unlocked.changes.ok_or("incremental switch read")?;
    assert_eq!(rows.len(), 1);
    let change = &rows[0];
    let row = change.index as usize;
    let mut entry = unlocked.model.layers.into_iter().next().ok_or("row")?;
    assert!(entry.info.clips.is_empty());
    assert_eq!((change.start, change.removed, change.total), (0, 0, 2));
    entry
        .info
        .clips
        .clone_from(&old_model.layers[row].info.clips);
    assert_eq!(entry.layer, sound);
    assert_eq!(entry.info, edit.get_model()?.layers[row].info);
    let revision = edit.document_revision()?;
    assert_eq!(
        edit.edit_selection(speed(), Some(revision))?.result,
        BridgeCutResult::Done
    );
    let delta = edit.read_timeline(Some(revision), None)?;
    assert_eq!(delta.revision, revision + 1);
    let full = edit.get_model()?;
    let changes = delta.changes.ok_or("expected incremental clip read")?;
    assert_eq!(changes.len(), 2);
    for (change, entry) in changes.iter().zip(delta.model.layers) {
        assert_eq!((change.start, change.removed, change.total), (1, 1, 2));
        let changed = &entry.info.clips;
        assert_eq!(changed.len(), 1);
        assert!((changed[0].speed_percent.ok_or("clip speed")? - 200.).abs() < 1e-8);
        assert_eq!(changed[0], full.layers[change.index as usize].info.clips[1]);
    }
    project.undo()?;
    assert_eq!(before, (row_clips(&picture), row_clips(&sound)));
    assert_eq!(
        edit.read_timeline(Some(delta.revision), None)?
            .changes
            .ok_or("undo read")?
            .len(),
        2
    );
    assert!(edit.read_timeline(Some(revision), None)?.changes.is_none());
    let end = picture.get_clips()?[1].end_frame;
    assert_eq!(
        edit.cut_trim(right, 27, end, false, false, false, None)?,
        BridgeCutResult::Done
    );
    assert_eq!(
        edit.edit_selection(speed(), None)?.result,
        BridgeCutResult::Done
    );
    let common = |frame| -> Result<(), Box<dyn std::error::Error>> {
        let t = edit.time_of_frame(frame)?;
        let at = lumit_core::time::Rational::new(t.num, t.den)?;
        let pic = &row_clips(&picture)[1];
        let snd = &row_clips(&sound)[1];
        assert_ne!(pic.place_start, snd.place_start);
        assert_eq!(
            pic.source_at(at).ok_or("picture")?,
            snd.source_at(at).ok_or("sound")?
        );
        Ok(())
    };
    common(30)?;
    common(44)?;
    project.undo()?;
    let trimmed = (row_clips(&picture), row_clips(&sound));
    let length = end - 27;
    for (frames, from_start) in [(length * 2, false), (length - 3, true)] {
        assert_eq!(
            edit.edit_selection(stretch(frames, from_start), None)?
                .result,
            BridgeCutResult::Done
        );
        let anchor = if from_start { end - frames } else { 27 };
        let shot = &picture.get_clips()?[1];
        let lead = &sound.get_clips()?[1];
        assert_eq!(shot.start_frame, anchor);
        assert_eq!(lead.start_frame, anchor - 7);
        assert_eq!(shot.end_frame, anchor + frames);
        assert_eq!(lead.end_frame, anchor + frames);
        common(33)?;
        common(44)?;
        project.undo()?;
        assert_eq!(trimmed, (row_clips(&picture), row_clips(&sound)));
    }
    use crate::api::effect::{BridgeKeyframe, BridgeScalar, BridgeSideInterp};
    let mut keys = Vec::new();
    for (frame, from) in [(0, 27), (10, 37), (16, 37), (30, 27)] {
        let t = edit.time_of_frame(from)?;
        keys.push(BridgeKeyframe {
            time: edit.time_of_frame(frame)?,
            value: t.num as f64 / t.den as f64,
            interp_in: BridgeSideInterp::Linear,
            interp_out: BridgeSideInterp::Linear,
        });
    }
    let curves = |linked| BridgeSelectionEdit::Curves {
        curves: vec![crate::api::cut::selection::BridgeClipCurve {
            clip: right,
            value: BridgeScalar::Keyframed(keys.clone()),
        }],
        linked,
    };
    assert_eq!(
        edit.edit_selection(curves(false), None)?.result,
        BridgeCutResult::Done
    );
    assert_eq!(row_clips(&sound), before.1);
    project.undo()?;
    assert_eq!(
        edit.edit_selection(curves(true), None)?.result,
        BridgeCutResult::Done
    );
    for f in [27, 33, 38, 43, 51, 57] {
        common(f)?;
    }
    project.undo()?;
    project.undo()?;
    assert_eq!(before, (row_clips(&picture), row_clips(&sound)));
    let result = separate()?;
    assert_eq!(result.result, BridgeCutResult::Done);
    let cloned = result.artwork.ok_or("independent source")?;
    assert_eq!(cloned.source, source.id());
    assert!(result.ranges.iter().any(|r| r.structural
        && r.composition == cloned.copy
        && r.before.is_none()
        && r.after.is_some()));
    let after = (row_clips(&picture), row_clips(&sound));
    assert_eq!(after.0[1].source.id(), cloned.copy);
    assert_eq!(after.0[0], before.0[0]);
    assert_eq!(after.1[0], before.1[0]);
    assert_ne!(after.0[1].source, before.0[1].source);
    assert_eq!(after.0[1].source, after.1[1].source);
    assert_eq!(after.0[1].link, after.1[1].link);
    assert_eq!(source.composition_use_count()?, 1);
    project.undo()?;
    assert_eq!(before, (row_clips(&picture), row_clips(&sound)));
    project.redo()?;
    assert_eq!(after, (row_clips(&picture), row_clips(&sound)));
    let saved = dir.path().join("nested.lum");
    project.save(saved.to_string_lossy().into_owned())?;
    let (doc, _) = lumit_project::open(&saved)?;
    assert_eq!(
        lumit_core::sequence::ownership::count_uses(&doc, source.id(), false, 10),
        1
    );
    assert_eq!(
        lumit_core::sequence::ownership::count_uses(&doc, after.0[1].source.id(), false, 10),
        1
    );
    assert_eq!(
        edit.cut_set_link(vec![right], false)?,
        BridgeCutResult::Done
    );
    assert_eq!(
        edit.cut_set_link(vec![right, after.1[1].id], true)?,
        BridgeCutResult::Done
    );
    let narration = row_clips(&sound);
    assert_eq!(
        edit.edit_selection(curves(true), None)?.result,
        BridgeCutResult::Done
    );
    assert_eq!(row_clips(&sound), narration);
    project.undo()?;
    assert_eq!(
        edit.edit_selection(stretch((end - 20) * 2, false), None)?
            .result,
        BridgeCutResult::Done
    );
    assert_eq!(row_clips(&sound), narration);
    project.undo()?;
    assert_eq!(separate()?.result, BridgeCutResult::Done);
    assert_eq!(row_clips(&sound)[1].source, after.1[1].source);
    project.close()?;
    Ok(())
}

#[test]
fn deleted_artwork_leaves_the_saved_file_but_undo_and_recovery_keep_it(
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let _journals = crate::api::state::journals_in(dir.path());
    let project = LumitBridgeState::new_project(None)?;
    let edit = project.new_composition("Cut".into(), None)?;
    let title = edit.create_artwork(
        BridgeArtwork::Title {
            name: "Removed text".into(),
        },
        Some(BridgeArtworkSpan {
            target: None,
            start_frame: 2,
            end_frame: Some(42),
        }),
    )?;
    let id = row_clips(&title.row)[0].source.id();
    let path = dir.path().join("private.lum");
    edit.cut_razor(vec![title.row.clone()], 20, true)?;
    for (n, remaining) in [true, false].into_iter().enumerate() {
        let clip = row_clips(&title.row)[0].id;
        assert_eq!(
            edit.cut_delete(vec![clip], false, true)?,
            BridgeCutResult::Done
        );
        project.save(path.to_string_lossy().into_owned())?;
        let (doc, _) = lumit_project::open(&path)?;
        assert_eq!(doc.comp(id).is_some(), remaining, "delete {n}");
        if remaining {
            let other = LumitBridgeState::new_project(None)?;
            let brought = other
                .bring_comps(
                    path.to_string_lossy().into_owned(),
                    vec![edit.id()],
                    false,
                    String::new(),
                )?
                .ok_or("import failed")?;
            let imported = brought.first().ok_or("lost composition")?;
            let layers = imported.get_layers()?;
            let copy = row_clips(layers.first().ok_or("lost layer")?)[0]
                .source
                .id();
            assert_ne!(copy, id);
            assert_eq!(other.composition_kinds()?.len(), 1);
            let target = dir.path().join("imported.lum");
            other.save(target.to_string_lossy().into_owned())?;
            other.close()?;
            let (reopened, _) = lumit_project::open(&target)?;
            assert_eq!(reopened.project_compositions().count(), 1);
            assert!(reopened.comp(copy).is_some());
            assert!(reopened.item_is_used(copy));
            assert!(serde_json::to_string(&reopened)?.contains("Removed text"));
        }
    }
    let (mut saved, _) = lumit_project::open(&path)?;
    assert!(!serde_json::to_string(&saved)?.contains("Removed text"));
    project.undo()?;
    assert_eq!(row_clips(&title.row)[0].source.id(), id);
    let journal = project
        .state()?
        .read()
        .map_err(|_| "state")?
        .journal
        .clone();
    let ops = journal
        .lock()
        .map_err(|_| "journal")?
        .as_ref()
        .ok_or("missing journal")?
        .read()?;
    for op in ops {
        lumit_core::ops::apply(&mut saved, &op)?;
    }
    assert!(saved.comp(id).is_some());
    assert!(saved.item_is_used(id));
    project.close()?;
    Ok(())
}

#[test]
fn copying_a_layer_keeps_the_routing_on_its_own_effect() -> Result<(), Box<dyn std::error::Error>> {
    let (project, comp, original, length) = cut_row(2);
    let source = comp.add_bus_layer(None)?;
    original.add_effect("audio_compressor".into())?;
    let effect = original.item()?.effects.first().ok_or("effect missing")?.id;
    original.set_audio_sidechain(effect, Some(source.id()))?;
    let sidechain = original
        .audio_sidechain_options(effect)?
        .ok_or("compressor sidechain")?;
    assert_eq!(sidechain.selected, Some(source.id()));
    let before = comp.document_revision()?;
    assert!(comp
        .precompose(vec![original.id()], "Invalid".into(), false, false, None)
        .is_err());
    assert_eq!(comp.document_revision()?, before);
    let nested = comp.precompose(
        vec![original.id(), source.id()],
        "Internal".into(),
        false,
        false,
        None,
    )?;
    let nested_id = match nested.item()?.kind {
        lumit_core::model::LayerKind::Precomp { comp } => comp,
        lumit_core::model::LayerKind::Sequence { clips } => clips[0].source.id(),
        _ => return Err("unexpected placement".into()),
    };
    let doc = comp.document()?;
    let inner = doc.comp(nested_id).ok_or("nested composition")?;
    let rack = inner
        .layers
        .iter()
        .find(|l| !l.effects.is_empty())
        .ok_or("compressor")?;
    let key = inner.layers.iter().find(|l| l.is_bus()).ok_or("key bus")?;
    assert_eq!(
        rack.audio_routes.sidechain_for(rack.effects[0].id),
        Some(key.id)
    );
    project.undo()?;
    let effects = original.duplicate_effects(vec![effect])?;
    assert_eq!(
        original.item()?.audio_routes.sidechain_for(effects[0]),
        Some(source.id())
    );
    project.undo()?;
    assert_eq!(original.item()?.audio_routes.sidechains.len(), 1);
    original.commit(lumit_core::ops::Op::SetLayerEffects {
        comp: comp.id(),
        layer: original.id(),
        effects: Vec::new(),
    })?;
    assert!(original.item()?.audio_routes.sidechains.is_empty());
    project.undo()?;
    assert_eq!(
        original.item()?.audio_routes.sidechain_for(effect),
        Some(source.id())
    );
    use crate::api::composition::layer_edit::BridgeLayerEdit as Edit;
    let selected = vec![original.id(), source.id()];
    let at = comp.document_revision()?;
    source.set_switch(crate::api::layer::BridgeLayerSwitch::Locked, true)?;
    let frozen = comp.document_revision()?;
    assert!(source
        .commit(lumit_core::ops::Op::SetLayerAudioLayout {
            comp: comp.id(),
            layer: source.id(),
            layout: lumit_core::mixer::AudioChannelLayout::Mono,
        })
        .is_err());
    for action in [
        Edit::NewBus { row: None },
        Edit::Gain { db: -3.0 },
        Edit::Remove,
    ] {
        assert!(comp
            .edit_layers(selected.clone(), action, Some(frozen))
            .is_err());
    }
    assert_eq!(comp.document_revision()?, frozen);
    assert_eq!(original.item()?.audio_gain_db, 0.0);
    project.undo()?;
    assert!(matches!(
        comp.edit_layers(selected.clone(), Edit::Duplicate, Some(at)),
        Err(crate::api::BridgeError::StaleEdit)
    ));
    let paired = comp.edit_layers(selected.clone(), Edit::Duplicate, None)?;
    let check =
        |layers: &[crate::api::layer::LayerReference]| -> Result<(), Box<dyn std::error::Error>> {
            let produced: Vec<_> = layers.iter().map(|l| l.item()).collect::<Result<_, _>>()?;
            let key = produced.iter().find(|l| l.is_bus()).ok_or("bus")?;
            let rack = produced
                .iter()
                .find(|l| !l.effects.is_empty())
                .ok_or("rack")?;
            assert_ne!(key.id, source.id());
            assert_ne!(rack.effects[0].id, effect);
            assert_eq!(
                rack.audio_routes.sidechain_for(rack.effects[0].id),
                Some(key.id)
            );
            Ok(())
        };
    check(&paired)?;
    project.undo()?;
    assert!(paired.iter().all(|l| l.item().is_err()));
    project.redo()?;
    check(&paired)?;
    let elsewhere = project.new_composition("Elsewhere".into(), None)?;
    let pasted = elsewhere.edit_layers(
        vec![],
        Edit::Paste {
            documents: vec![original.copy_layer()?, source.copy_layer()?],
            at_frame: Some(11),
        },
        None,
    )?;
    check(&pasted)?;
    source.delete()?;
    assert!(original.item()?.audio_routes.sidechains.is_empty());
    check(&paired)?;
    project.undo()?;
    assert_eq!(
        original.item()?.audio_routes.sidechain_for(effect),
        Some(source.id())
    );
    let copied = comp.paste_layer(original.copy_layer()?, None)?;
    let duplicate = original.duplicate()?;
    let tail = original.split_at(length)?;
    let mut effects = std::collections::BTreeSet::new();
    let mut pieces = std::collections::BTreeSet::new();
    for row in [original.clone(), copied, duplicate, tail] {
        let l = row.item()?;
        let fx = l.effects.first().ok_or("effect missing")?;
        assert!(effects.insert(fx.id));
        assert_eq!(l.audio_routes.sidechain_for(fx.id), Some(source.id()));
        for clip in row_clips(&row) {
            assert!(pieces.insert(clip.id));
        }
    }
    let other = project.new_composition("Other".into(), None)?;
    let outside = other.paste_layer(original.copy_layer()?, None)?;
    assert!(outside.item()?.audio_routes.sidechains.is_empty());
    project.close()?;
    Ok(())
}

#[test]
fn native_timing_edits_keep_their_layer_owners_and_undo_together(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::composition::layer_edit::BridgeLayerEdit as Edit;
    use crate::api::layer::BridgeLayerSwitch;
    let project = LumitBridgeState::new_project(None)?;
    let source = project.new_composition("Shot".into(), None)?;
    source.add_solid_layer(None)?;
    let edit = project.new_composition("Scene".into(), None)?;
    let a = edit.add_precomp_layer(&source, None, Some(12))?;
    let b = edit.add_precomp_layer(&source, None, Some(40))?;
    let selected = vec![a.id(), b.id()];
    let initial = a.get_info()?;
    let change = |at| edit.edit_layers(selected.clone(), Edit::Retime { enabled: true }, Some(at));
    b.set_switch(BridgeLayerSwitch::Locked, true)?;
    let rev = edit.document_revision()?;
    assert!(change(rev).is_err());
    assert_eq!(edit.document_revision()?, rev);
    assert_eq!(a.get_info()?, initial);
    project.undo()?;
    assert!(change(rev).is_err());
    let rev = edit.document_revision()?;
    change(rev)?;
    assert_eq!(edit.document_revision()?, rev + 1);
    let ra = a.get_retime_property()?.ok_or("first map")?;
    let rb = b.get_retime_property()?.ok_or("second map")?;
    assert_ne!(ra, rb);
    let missing = Edit::RetimeMaps {
        maps: vec![(a.id(), ra.clone()), (a.id(), ra.clone())],
    };
    assert!(edit.edit_layers(selected.clone(), missing, None).is_err());
    assert_eq!(edit.document_revision()?, rev + 1);
    project.undo()?;
    assert_eq!(a.get_info()?, initial);
    assert!(b.get_retime_property()?.is_none());
    project.redo()?;
    let at = edit.document_revision()?;
    edit.edit_layers(
        selected.clone(),
        Edit::Stretch {
            speed_percent: 200.,
        },
        Some(at),
    )?;
    assert_ne!(a.get_retime_property()?, Some(ra.clone()));
    assert_ne!(b.get_retime_property()?, Some(rb.clone()));
    for layer in [a.clone(), b.clone()] {
        assert!(
            matches!(layer.item()?.kind,lumit_core::model::LayerKind::Precomp{comp} if comp==source.id())
        );
        let placed = layer.get_clips()?;
        assert_eq!(placed.len(), 1);
        assert!(placed[0].retimed);
    }
    project.undo()?;
    assert_eq!(a.get_retime_property()?, Some(ra));
    assert_eq!(b.get_retime_property()?, Some(rb));
    project.close()?;
    Ok(())
}

#[test]
fn a_split_title_and_another_row_publish_once_or_leave_no_copy(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::effect::BridgeScalar;
    use crate::api::layer::BridgeLayerSwitch;

    let project = LumitBridgeState::new_project(None)?;
    let edit = project.new_composition("Edit".into(), None)?;
    let other = edit.add_solid_layer(None)?;
    let title = edit.create_artwork(
        BridgeArtwork::Title { name: "One".into() },
        Some(BridgeArtworkSpan {
            target: None,
            start_frame: 2,
            end_frame: Some(42),
        }),
    )?;
    edit.cut_razor(vec![title.row.clone()], 20, true)?;
    let clips = row_clips(&title.row);
    let id = title.row.id();
    let clip = clips[0].id;
    let read = edit.read_artwork(id, clip, None)?.ok_or("no title")?;
    assert!(read.shared);
    let initial = read.entry.layer;
    let text = initial.get_text()?.ok_or("not text")?.text;
    let before = title.row.document()?.items.len();
    let stage = || -> Result<_, Box<dyn std::error::Error>> {
        let rev = edit.document_revision()?;
        let change = project.begin_property_edit(Some(rev))?;
        let copy = change.stage_artwork(&edit, id, clip, &initial)?;
        assert_ne!(copy.content, initial);
        let second = change.stage_artwork(&edit, id, clip, &initial)?;
        assert_eq!(copy.content, second.content);
        assert_eq!(copy.ids, second.ids);
        let mut layer = copy.content.clone();
        layer.edit = Some(change.clone());
        let mut document = layer.get_text()?.ok_or("no copy")?;
        document.text = "Two".into();
        layer.set_text(document)?;
        assert_eq!(layer.get_text()?.ok_or("edited")?.text, "Two");
        assert_eq!(initial.get_text()?.ok_or("original")?.text, text);
        assert_eq!(edit.document_revision()?, rev);
        assert_eq!(title.row.document()?.items.len(), before);
        let mut second = other.clone();
        second.edit = Some(change.clone());
        Ok((change, second, copy.content))
    };
    let no_change = project.begin_property_edit(None)?;
    no_change.stage_artwork(&edit, id, clip, &initial)?;
    assert!(!no_change.finish()?);
    other.set_switch(BridgeLayerSwitch::Locked, true)?;
    let locked_at = edit.document_revision()?;
    let (change, second, _) = stage()?;
    assert!(second.set_volume_db(BridgeScalar::Static(-6.0)).is_err());
    assert!(change.finish().is_err());
    assert_eq!(edit.document_revision()?, locked_at);
    assert_eq!(title.row.document()?.items.len(), before);
    other.set_switch(BridgeLayerSwitch::Locked, false)?;
    let (stale, _, _) = stage()?;
    other.rename("Newer".into())?;
    assert!(stale.finish().is_err());
    assert_eq!(title.row.document()?.items.len(), before);
    assert!(project.begin_property_edit(Some(locked_at)).is_err());

    let rev = edit.document_revision()?;
    let (change, second, copy) = stage()?;
    second.rename("Together".into())?;
    assert!(change.finish()?);
    assert!(second.get_name().is_err());
    assert_eq!(edit.document_revision()?, rev + 1);
    assert_eq!(edit.artwork_layer(id, clip)?, Some(copy.clone()));
    assert_eq!(edit.artwork_layer(id, clips[1].id)?, Some(initial.clone()));
    assert_eq!(other.get_name()?, "Together");
    assert_eq!(copy.get_text()?.ok_or("text")?.text, "Two");
    project.undo()?;
    assert_eq!(edit.artwork_layer(id, clip)?, Some(initial));
    assert_eq!(title.row.document()?.items.len(), before);
    assert_eq!(other.get_name()?, "Newer");
    project.redo()?;
    assert_eq!(edit.artwork_layer(id, clip)?, Some(copy));
    assert_eq!(other.get_name()?, "Together");
    let how = BridgeCutMove {
        overlap: false,
        ripple: false,
        nudge_ticks: 0,
        transition: None,
    };
    assert_eq!(read.clock.source_frame(10)?, 8);
    assert_eq!(
        edit.cut_move(vec![clip], clip, 50, None, false, how)?,
        BridgeCutResult::Done
    );
    assert_eq!(read.clock.source_frame(10)?, 8);
    assert_eq!(read.clock.programme_frame(8, 10), Some(10));
    let now = edit
        .read_artwork(id, clip, None)?
        .ok_or("missing moved title")?;
    assert_eq!(now.clock.source_frame(10)?, 0);
    assert_eq!(now.clock.programme_frame(8, 10), Some(60));
    let group = edit.group_layers(vec![id], "Slow".into())?;
    let curve = group_clock_tests::keyed(lumit_core::anim::SideInterp::Linear, [(0, 0.), (10, 5.)]);
    title.row.commit(Op::SetGroupRetime {
        comp: edit.id(),
        group,
        retime: Some(curve),
    })?;
    let slowed = edit.read_artwork(id, clip, None)?.ok_or("no title")?;
    assert_eq!(slowed.clock.source_frame(120)?, 8);
    assert_eq!(slowed.clock.programme_frame(8, 120), Some(120));
    assert_eq!(edit.cut_nested_frame(id, clip, 120)?, 8);
    Ok(())
}

#[test]
#[cfg(feature = "media")]
fn replacing_a_ramped_voice_keeps_the_automation_and_uses_the_full_source_range(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::cut::selection::{BridgeClipCurve, BridgeSelectionEdit};
    use crate::api::effect::{BridgeKeyframe, BridgeScalar, BridgeSideInterp};
    let dir = tempfile::tempdir()?;
    let project = LumitBridgeState::new_project(None)?;
    let host = project.new_composition("Programme".into(), None)?;
    let mut items = Vec::new();
    for name in ["guide", "dub"] {
        let path = dir.path().join(format!("{name}.wav"));
        std::fs::write(&path, click_wav())?;
        items.push(project.import_footage(path.to_string_lossy().into_owned())?);
    }
    host.add_audio_layer(&items[0], None)?;
    let sound = host.get_layers()?[0].clone();
    let clip = sound.get_clips()?[0].id;
    sound.set_clip_gain(clip, -9.0)?;
    sound.add_clip_effect(clip, "audio_compressor".into())?;
    let mut keys = Vec::new();
    for (frame, value) in [(0, 0.25), (40, 2.75), (80, 2.75), (180, 0.25)] {
        keys.push(BridgeKeyframe {
            time: host.time_of_frame(frame)?,
            value,
            interp_in: BridgeSideInterp::Linear,
            interp_out: BridgeSideInterp::Linear,
        });
    }
    let curve = BridgeClipCurve {
        clip,
        value: BridgeScalar::Keyframed(keys),
    };
    assert_eq!(
        host.edit_selection(
            BridgeSelectionEdit::Curves {
                curves: vec![curve],
                linked: true
            },
            None
        )?
        .result,
        BridgeCutResult::Done
    );
    let before = row_clips(&sound);
    let revision = host.document_revision()?;
    let replace = |num| {
        host.edit_selection(
            BridgeSelectionEdit::Replace {
                clip,
                footage: items[1].id(),
                source_in: BridgeRational { num, den: 4 },
                linked: true,
            },
            Some(revision),
        )
    };
    assert_eq!(replace(3)?.result, BridgeCutResult::Limit);
    assert_eq!(host.document_revision()?, revision);
    assert_eq!(row_clips(&sound), before);
    assert_eq!(replace(1)?.result, BridgeCutResult::Done);
    let mut expected = before.clone();
    expected[0].source = lumit_core::sequence::ClipSource::Footage(items[1].id());
    assert_eq!(row_clips(&sound), expected);
    project.undo()?;
    assert_eq!(row_clips(&sound), before);
    project.redo()?;
    assert_eq!(row_clips(&sound), expected);
    items[0].set_trim(Some(BridgeRational { num: 3, den: 4 }), None)?;
    let revision = host.document_revision()?;
    assert_eq!(host.cut_add_take(clip, &items[0])?, BridgeCutResult::Limit);
    assert_eq!(host.document_revision()?, revision);
    assert_eq!(row_clips(&sound), expected);
    items[0].set_trim(None, None)?;
    assert_eq!(host.cut_add_take(clip, &items[0])?, BridgeCutResult::Done);
    let added = row_clips(&sound);
    let span = added[0].source_bounds().ok_or("no take bounds")?;
    assert_eq!(span.0, lumit_core::time::Rational::ZERO);
    assert_eq!(added[0].id, clip);
    assert_eq!(added[0].gain_level(), -9.0);
    assert_eq!(host.cut_delete_take(clip, 0)?, BridgeCutResult::Done);
    assert_eq!(row_clips(&sound), expected);
    project.close()?;
    Ok(())
}

#[test]
fn moving_native_artwork_keeps_layer_identity_clock_group_and_undo(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::layer::{BridgeLayerSwitch, BridgeSpan};
    let project = LumitBridgeState::new_project(None)?;
    let shot = project.new_composition("Shot".into(), None)?;
    let title = shot
        .create_artwork(
            BridgeArtwork::Title {
                name: "First".into(),
            },
            None,
        )?
        .content;
    let shape = shot
        .create_artwork(
            BridgeArtwork::Rectangle {
                name: "Accent".into(),
            },
            None,
        )?
        .content;
    for layer in [&title, &shape] {
        layer.set_span(BridgeSpan {
            in_point: shot.time_of_frame(4)?,
            start_offset: shot.time_of_frame(2)?,
            out_point: shot.time_of_frame(48)?,
        })?;
    }
    let ids = vec![title.id(), shape.id()];
    let group = shot.group_layers(ids.clone(), "Artwork".into())?;
    let host = project.new_composition("Programme".into(), None)?;
    assert_eq!(host.cut_place_comp(None, &shot, 12)?, BridgeCutResult::Done);
    let placement = host.get_layers()?[0].get_clips()?[0].id;
    let move_group = |layers, into| {
        host.cut_move_across_composition(placement, vec![], Some(layers), into, true, 26)
    };
    shape.set_switch(BridgeLayerSwitch::Locked, true)?;
    let rev = host.document_revision()?;
    assert_eq!(
        move_group(ids.clone(), false)?.result,
        BridgeCutResult::Locked
    );
    assert_eq!(host.document_revision()?, rev);
    project.undo()?;
    let rev = host.document_revision()?;
    let top = shot.get_layers()?[0].id();
    assert_eq!(
        move_group(vec![top], false)?.issue,
        Some(crate::api::cut::fold::BridgeFoldIssue::Group)
    );
    assert_eq!(host.document_revision()?, rev);
    let before = shot
        .document()?
        .comp(shot.id())
        .ok_or("missing composition")?
        .clone();
    let lifted = move_group(ids.clone(), false)?;
    assert_eq!(lifted.issue, None);
    assert_eq!(lifted.frame, Some(38));
    assert_eq!(host.document_revision()?, rev + 1);
    let doc = host.document()?;
    let outside = doc.comp(host.id()).ok_or("missing parent")?;
    assert_eq!(outside.groups[0].id, group);
    assert_eq!(outside.groups, before.groups);
    for (old, new) in before.layers.iter().zip(&outside.layers) {
        assert_eq!(old.id, new.id);
        assert_eq!(old.kind, new.kind);
        assert_eq!(new.start_offset, outside.frame_rate.time_of_frame(14)?);
        assert_eq!(new.in_point, outside.frame_rate.time_of_frame(16)?);
        assert_eq!(new.out_point, outside.frame_rate.time_of_frame(60)?);
    }
    assert_eq!(move_group(ids, true)?.result, BridgeCutResult::Done);
    assert_eq!(host.document()?.comp(shot.id()), Some(&before));
    project.undo()?;
    assert_eq!(host.document()?.comp(host.id()), Some(outside));
    project.undo()?;
    assert_eq!(host.document()?.comp(shot.id()), Some(&before));
    Ok(())
}

#[test]
fn a_composition_cannot_contain_itself_through_clips_or_layers() -> Result<(), BridgeError> {
    use crate::api::layer::BridgeLayerKind;
    use lumit_core::model::LayerKind;
    use lumit_core::ops::{Op, OpError};

    let project = LumitBridgeState::new_project(None)?;
    let inner = project.new_composition("Inner".into(), None)?;
    let shape = inner.add_solid_layer(None)?;
    let outer = project.new_composition("Outer".into(), None)?;
    let placed = outer.add_precomp_layer(&inner, None, None)?;
    assert_eq!(placed.get_kind()?, BridgeLayerKind::Precomp);
    assert_eq!(placed.get_name()?, "Inner");
    assert!(matches!(
        placed.get_source_item()?,
        Some(ItemReference::Composition(_))
    ));
    assert!(matches!(
        outer.add_precomp_layer(&outer, None, None),
        Err(BridgeError::OpError(OpError::NestingLoop))
    ));
    assert_eq!(outer.get_layers()?.len(), 1);

    let edit = project.new_composition("Programme".into(), None)?;
    let allowed = || -> Result<bool, BridgeError> {
        Ok(inner
            .replacement_sources(vec![shape.id()])?
            .iter()
            .any(|(item, _)| item == &ItemReference::Composition(edit.clone())))
    };
    assert!(allowed()?);
    assert_eq!(edit.cut_place_comp(None, &outer, 0)?, BridgeCutResult::Done);
    let at = inner.document_revision()?;
    assert!(!allowed()?);
    assert!(matches!(
        inner.edit_layers(
            vec![shape.id()],
            crate::api::composition::layer_edit::BridgeLayerEdit::ReplaceSource {
                item: ItemReference::Composition(edit.clone())
            },
            Some(at)
        ),
        Err(BridgeError::OpError(OpError::NestingLoop))
    ));
    assert!(matches!(
        inner.add_precomp_layer(&edit, None, None),
        Err(BridgeError::OpError(OpError::NestingLoop))
    ));
    assert_eq!(
        inner.cut_place_comp(None, &edit, 0)?,
        BridgeCutResult::NestingLoop
    );

    let repeated = inner.place_items(
        vec![
            shape.get_source_item()?.ok_or(BridgeError::InvalidItem)?,
            ItemReference::Composition(edit.clone()),
        ],
        Default::default(),
    );
    assert!(matches!(
        repeated,
        Err(BridgeError::OpError(OpError::NestingLoop))
    ));
    assert_eq!(inner.get_layers()?.len(), 1);
    let kind = LayerKind::Precomp { comp: edit.id() };
    assert!(matches!(
        shape.commit(Op::SetLayerKind {
            comp: inner.id(),
            layer: shape.id(),
            kind: Box::new(kind)
        }),
        Err(BridgeError::OpError(OpError::NestingLoop))
    ));
    assert_eq!(inner.document_revision()?, at);
    project.undo()?;
    assert!(allowed()?);
    Ok(())
}
