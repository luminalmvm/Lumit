#![allow(clippy::unwrap_used)]
use super::super::tests::{doc_with_audio_layers, tone};
use super::super::{heard_fingerprint, mix_fingerprint};
use super::*;
use lumit_core::anim::Property;
use lumit_core::fx::drivers::frequency_band::track::{BandRange, BandWant};
use lumit_core::fx::registry::AudioTap;
use lumit_core::model::{EffectInstance, EffectValue};

fn gain(db: f64) -> EffectInstance {
    let mut e = lumit_core::fx::builtins::instantiate("audio_gain").unwrap();
    let row = e.params.iter_mut().find(|p| p.id == "gain").unwrap();
    row.value = EffectValue::Float(Property::fixed(db));
    e
}

fn band(tap: &DocumentAudio<'_>, layer: Option<Uuid>) -> f32 {
    let want = BandWant {
        layer,
        clip: None,
        range: BandRange::Fixed(20.0, 20_000.0),
    };
    let track = tap.band_track(&want).unwrap();
    track.db.iter().copied().fold(f32::MIN, f32::max)
}

fn window(tap: &DocumentAudio<'_>, layer: Option<Uuid>) -> f32 {
    let mut out = Vec::new();
    if tap.strip(layer, None, 0.0, 0.05, &mut out).is_none() {
        return f32::MIN;
    }
    let power = out.iter().map(|s| s * s).sum::<f32>() / out.len() as f32;
    10.0 * power.log10()
}

#[test]
fn a_reaction_hears_the_audio_effects_on_a_layer_a_bus_and_a_nested_comp() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = tone(dir.path()) else {
        return;
    };
    let (mut doc, comp_id, rows) = doc_with_audio_layers(&path, 1);
    let mut bus = doc.comp(comp_id).unwrap().layers[0].clone();
    bus.id = Uuid::now_v7();
    bus.kind = lumit_core::model::LayerKind::Null;
    let bus_id = bus.id;
    let layers = &mut doc.comp_mut(comp_id).unwrap().layers;
    layers[0].audio_routes.output = Some(bus_id);
    layers.push(bus);
    let levels = |doc: &Document| {
        let doc = Arc::new(doc.clone());
        let tap = DocumentAudio::new(&doc, doc.comp(comp_id).unwrap(), 0.5);
        [Some(rows[0]), Some(bus_id), None].map(|of| (band(&tap, of), window(&tap, of)))
    };
    let lowered = |now: &[(f32, f32)], from: &[(f32, f32)], by: &[f32]| {
        for ((now, from), by) in now.iter().zip(from).zip(by) {
            assert!((from.0 - now.0 - by).abs() < 0.2, "{now:?} {from:?} {by}");
        }
    };
    let dry = levels(&doc);

    doc.comp_mut(comp_id).unwrap().layers[0].effects = vec![gain(-12.0)];
    let layer = levels(&doc);
    lowered(&layer, &dry, &[12.0; 3]);
    let before_them = "Audio level hears it before them";
    assert_eq!(layer.map(|l| l.1), dry.map(|l| l.1), "{before_them}");
    doc.comp_mut(comp_id).unwrap().layers[1].effects = vec![gain(-6.0)];
    let bus = levels(&doc);
    lowered(&bus, &dry, &[12.0, 18.0, 18.0]);
    assert_eq!(bus[2].1, dry[2].1, "{before_them}");

    let mut outer = doc.comp(comp_id).unwrap().clone();
    outer.id = Uuid::now_v7();
    outer.layers.truncate(1);
    outer.layers[0].id = Uuid::now_v7();
    outer.layers[0].kind = lumit_core::model::LayerKind::Precomp { comp: comp_id };
    outer.layers[0].audio_routes = Default::default();
    outer.layers[0].effects = vec![gain(-3.0)];
    let outer_id = outer.id;
    doc.items
        .push(lumit_core::model::ProjectItem::Composition(Arc::new(outer)));
    let doc = Arc::new(doc);
    let tap = DocumentAudio::new(&doc, doc.comp(outer_id).unwrap(), 0.5);
    let whole = (band(&tap, None), window(&tap, None));
    lowered(&[whole], &dry[2..], &[21.0]);
    assert_eq!(whole.1, dry[2].1, "{before_them}");
}

#[test]
fn an_audio_effect_renames_the_mix_and_one_that_draws_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = tone(dir.path()) else {
        return;
    };
    let (mut doc, comp_id, rows) = doc_with_audio_layers(&path, 1);
    let named = |doc: &Document| {
        let doc = Arc::new(doc.clone());
        let comp = doc.comp(comp_id).unwrap();
        let heard = [None, Some(rows[0])].map(|of| heard_fingerprint(&doc, comp, of));
        (heard, mix_fingerprint(&doc, comp))
    };
    let first = gain(-12.0);
    let put = |doc: &mut Document, effects: Vec<EffectInstance>| {
        doc.comp_mut(comp_id).unwrap().layers[0].effects = effects;
    };
    put(&mut doc, vec![first.clone()]);
    let quiet = named(&doc);
    let blur = lumit_core::fx::builtins::instantiate("glow").unwrap();
    put(&mut doc, vec![blur, first]);
    assert_eq!(named(&doc), quiet);
    put(&mut doc, vec![gain(-6.0)]);
    let (heard, mix) = named(&doc);
    assert!(heard.iter().zip(quiet.0).all(|(now, was)| *now != was));
    assert_eq!(mix, quiet.1, "and only for what hears it");
}

#[test]
fn an_audio_effect_driven_by_the_mix_it_is_in_hears_that_mix_without_it() {
    use lumit_core::reactions::{react, Ask, Hearing, Reaction};
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = tone(dir.path()) else {
        return;
    };
    let (mut doc, comp_id, _) = doc_with_audio_layers(&path, 1);
    let comp = doc.comp_mut(comp_id).unwrap();
    let driven = gain(-12.0);
    let ask = Ask {
        reaction: Reaction::Pulse,
        hearing: Hearing::Comp,
        amount: Some(6.0),
        at: 0.0,
    };
    let graph = react(comp, &comp.layers[0].graph, &driven, &["gain"], ask).unwrap();
    comp.layers[0].graph = graph;
    comp.layers[0].effects = vec![driven];
    let doc = Arc::new(doc);
    let tap = DocumentAudio::new(&doc, doc.comp(comp_id).unwrap(), 0.5);
    assert!(band(&tap, None) < 0.0);
}
