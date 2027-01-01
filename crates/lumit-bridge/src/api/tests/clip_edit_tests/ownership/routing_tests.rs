use super::*;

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
    for action in [Edit::NewBus { row: None }, Edit::Gain { db: -3.0 }] {
        assert!(comp
            .edit_layers(vec![source.id()], action, Some(frozen))
            .is_err());
    }
    assert!(comp
        .edit_layers(vec![source.id()], Edit::Remove, Some(frozen))
        .is_err());
    assert_eq!(comp.document_revision()?, frozen);
    assert_eq!(original.item()?.audio_gain_db, 0.0);
    comp.edit_layers(selected.clone(), Edit::Remove, Some(frozen))?;
    assert!(original.item().is_err());
    assert!(source.item()?.switches.locked);
    project.undo()?;
    assert_eq!(
        original.item()?.audio_routes.sidechain_for(effect),
        Some(source.id())
    );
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
