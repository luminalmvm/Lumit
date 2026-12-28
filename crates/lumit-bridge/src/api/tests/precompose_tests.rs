use super::*;

#[test]
fn precompose_packs_the_chosen_layers_and_leaves_one_precomp_behind() -> Result<(), BridgeError> {
    use crate::api::layer::BridgeLayerKind;

    let project = LumitBridgeState::new_project(None)?;
    let comp = project.new_composition("Scene".into(), None)?;
    let bottom = comp.add_solid_layer(None)?;
    let middle = comp.add_solid_layer(None)?;
    let top = comp.add_solid_layer(None)?;
    let spans: Vec<_> = [&bottom, &middle, &top]
        .iter()
        .map(|l| l.get_span())
        .collect::<Result<_, _>>()?;

    let packed = comp.precompose(
        vec![middle.layer_id, bottom.layer_id],
        String::new(),
        false,
        false,
        None,
    )?;

    let after = comp.get_layers()?;
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].layer_id, top.layer_id);
    assert_eq!(after[1].layer_id, packed.layer_id);
    assert_eq!(packed.get_kind()?, BridgeLayerKind::Precomp);
    assert_eq!(packed.get_name()?, "Pre-comp 1");

    let Some(ItemReference::Composition(inner)) = packed.get_source_item()? else {
        return Err(BridgeError::InvalidComp);
    };
    let inside = inner.get_layers()?;
    assert_eq!(inside.len(), 2);
    assert_eq!(inside[0].layer_id, middle.layer_id);
    assert_eq!(inside[1].layer_id, bottom.layer_id);
    assert_eq!(inside[0].get_span()?, spans[1]);
    assert_eq!(inside[1].get_span()?, spans[0]);
    assert_eq!(inner.duration_frames()?, comp.duration_frames()?);
    assert_eq!(packed.get_span()?, spans[2]);

    project.undo()?;
    let back = comp.get_layers()?;
    assert_eq!(back.len(), 3);
    assert_eq!(back[0].layer_id, top.layer_id);
    assert_eq!(back[1].layer_id, middle.layer_id);
    assert_eq!(back[2].layer_id, bottom.layer_id);

    let left = comp.precompose(vec![top.layer_id], String::new(), true, false, None)?;
    assert_eq!(left.layer_id, top.layer_id);
    let Some(ItemReference::Composition(inner)) = left.get_source_item()? else {
        return Err(BridgeError::InvalidComp);
    };
    let inside = inner.get_layers()?;
    assert!(inside.len() == 1 && inside[0].layer_id != top.layer_id);
    Ok(())
}

#[test]
fn precomposing_words_wider_than_the_comp_keeps_them_whole() -> Result<(), BridgeError> {
    let project = LumitBridgeState::new_project(None)?;
    let comp = project.new_composition("Scene".into(), None)?;
    let words = comp.add_text_layer(None)?;
    let mut text = words.get_text()?.ok_or(BridgeError::InvalidLayer)?;
    text.text = "Past the edge ".repeat(20);
    words.set_text(text)?;
    let (doc, scene, row) = (words.document()?, comp.composition()?, words.item()?);
    let (wide, _) = lumit_text::seed::seed_size(&doc, &scene, &row);
    assert!(wide > comp.composition()?.width);

    let packed = comp.precompose(vec![words.layer_id], String::new(), true, false, None)?;
    let Some(ItemReference::Composition(inner)) = packed.get_source_item()? else {
        return Err(BridgeError::InvalidComp);
    };
    assert_eq!(inner.composition()?.width, wide);
    Ok(())
}

#[test]
fn precompose_adjusting_the_duration_trims_the_new_comp_to_the_selection() -> Result<(), BridgeError>
{
    use crate::api::effect::BridgeRational;
    use crate::api::layer::BridgeSpan;

    let project = LumitBridgeState::new_project(None)?;
    let comp = project.new_composition("Scene".into(), None)?;
    let solid = comp.add_solid_layer(None)?;

    let span = BridgeSpan {
        in_point: BridgeRational { num: 5, den: 1 },
        out_point: BridgeRational { num: 7, den: 1 },
        start_offset: BridgeRational { num: 5, den: 1 },
    };
    solid.set_span(span)?;

    let packed = comp.precompose(vec![solid.layer_id], "Trimmed".into(), false, true, None)?;

    let Some(ItemReference::Composition(inner)) = packed.get_source_item()? else {
        return Err(BridgeError::InvalidComp);
    };

    assert_eq!(inner.duration_frames()?, 2 * comp.duration_frames()? / 30);

    let inside = inner.get_layers()?[0].get_span()?;
    assert_eq!(inside.in_point, BridgeRational { num: 0, den: 1 });
    assert_eq!(inside.out_point, BridgeRational { num: 2, den: 1 });
    assert_eq!(inside.start_offset, BridgeRational { num: 0, den: 1 });

    assert_eq!(packed.get_span()?, span);
    Ok(())
}

#[cfg(feature = "media")]
#[test]
fn replacing_a_picture_and_its_sound_is_one_edit_or_none() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::api::composition::layer_edit::BridgeLayerEdit;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("dialogue.wav");
    std::fs::write(&path, click_wav())?;
    let project = LumitBridgeState::new_project(None)?;
    let scene = project.new_composition("Programme".into(), None)?;
    let picture = scene.add_solid_layer(None)?;
    let wav = project.import_footage(path.to_string_lossy().into_owned())?;
    scene.add_footage_layer(&wav, None, None)?;
    let sound = scene
        .get_layers()?
        .into_iter()
        .find(|l| l.id() != picture.id())
        .ok_or(BridgeError::InvalidLayer)?;
    sound.commit(lumit_core::ops::Op::SetLayerKind {
        comp: scene.id(),
        layer: sound.id(),
        kind: Box::new(lumit_core::model::LayerKind::Footage { item: wav.id() }),
    })?;
    let sources =
        || -> Result<_, BridgeError> { Ok((picture.get_source_item()?, sound.get_source_item()?)) };
    let original = sources()?;
    let other = project.new_composition("Other".into(), None)?;
    other.add_solid_layer(None)?;
    let source = ItemReference::Composition(other.clone());
    let selected = vec![picture.id(), sound.id()];
    let offered = || -> Result<_, BridgeError> {
        Ok(scene
            .replacement_sources(selected.clone())?
            .iter()
            .any(|(s, _)| *s == source))
    };
    let replace = |at| {
        scene.edit_layers(
            selected.clone(),
            BridgeLayerEdit::ReplaceSource {
                item: source.clone(),
            },
            Some(at),
        )
    };
    let initial = scene.document_revision()?;
    assert!(!offered()?);
    assert!(replace(initial).is_err());
    assert_eq!(scene.document_revision()?, initial);
    assert_eq!(sources()?, original);
    other.add_footage_layer(&wav, None, None)?;
    let ready = scene.document_revision()?;
    assert!(offered()?);
    assert!(replace(initial).is_err());
    assert_eq!(scene.document_revision()?, ready);
    assert_eq!(sources()?, original);
    replace(ready)?;
    assert_eq!(scene.document_revision()?, ready + 1);
    let after = (Some(source.clone()), Some(source.clone()));
    assert_eq!(sources()?, after);
    assert!(!picture.get_info()?.switches.audible);
    assert!(sound.get_info()?.switches.audible);
    project.undo()?;
    assert_eq!(sources()?, original);
    project.redo()?;
    assert_eq!(sources()?, after);
    Ok(())
}

/// A comp nests into another as a Precomp layer, and refuses to nest into
/// itself — the one cycle a user reaches by accident.
#[test]
fn a_composition_nests_into_another_but_not_into_itself() {
    use crate::api::layer::BridgeLayerKind;

    let project = LumitBridgeState::new_project(None).expect("a new project");
    let inner = project.new_composition("Inner".into(), None).expect("comp");
    let outer = project.new_composition("Outer".into(), None).expect("comp");

    let placed = outer.add_precomp_layer(&inner, None, None).expect("nested");
    assert_eq!(placed.get_kind().expect("kind"), BridgeLayerKind::Precomp);
    assert_eq!(placed.get_name().expect("name"), "Inner");

    // The layer points back at the comp it draws, which is what the Hierarchy
    // panel walks.
    let source = placed.get_source_item().expect("source").expect("some");
    assert!(matches!(source, ItemReference::Composition(_)));

    assert!(matches!(
        outer.add_precomp_layer(&outer, None, None),
        Err(BridgeError::OpError(lumit_core::ops::OpError::NestingLoop))
    ));
    assert_eq!(outer.get_layers().expect("layers").len(), 1);
}
