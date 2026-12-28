#![allow(clippy::unwrap_used)]
use super::super::tests::{doc_with_audio_layers, tone};
use super::super::{mix_fingerprint, with_cached_audio};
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
    tap.strip(layer, None, 0.0, 0.05, &mut out).unwrap();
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
    let lowered = |now: [(f32, f32); 3], from: [(f32, f32); 3], by: [f32; 3]| {
        for ((now, from), by) in now.iter().zip(from).zip(by) {
            assert!((from.0 - now.0 - by).abs() < 0.2, "{now:?} {from:?} {by}");
            assert!((from.1 - now.1 - by).abs() < 0.2, "{now:?} {from:?} {by}");
        }
    };
    let dry = levels(&doc);

    doc.comp_mut(comp_id).unwrap().layers[0].effects = vec![gain(-12.0)];
    lowered(levels(&doc), dry, [12.0; 3]);
    doc.comp_mut(comp_id).unwrap().layers[1].effects = vec![gain(-6.0)];
    lowered(levels(&doc), dry, [12.0, 18.0, 18.0]);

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
    lowered([whole; 3], dry, [21.0; 3]);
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
        mix_fingerprint(&doc, doc.comp(comp_id).unwrap())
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
    {
        let doc = Arc::new(doc.clone());
        let tap = DocumentAudio::new(&doc, doc.comp(comp_id).unwrap(), 0.5);
        let mut out = Vec::new();
        let read = |out: &mut Vec<f32>| tap.strip(Some(rows[0]), None, 0.0, 0.05, out);
        assert!(with_cached_audio(|| read(&mut out)).is_none());
        assert!(read(&mut out).is_some());
        assert!(with_cached_audio(|| read(&mut out)).is_some());
    }
    put(&mut doc, vec![gain(-6.0)]);
    assert_ne!(named(&doc), quiet);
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
