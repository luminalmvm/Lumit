#![allow(clippy::unwrap_used)]
use super::super::tests::{doc_with_audio_layers, tone};
use super::super::with_cached_audio;
use super::*;
use lumit_core::fx::registry::AudioTap;

fn want(layer: Uuid, low: f64, high: f64) -> BandWant<'static> {
    BandWant {
        layer: Some(layer),
        clip: None,
        range: BandRange::Fixed(low, high),
    }
}

#[test]
fn only_the_layer_asked_for_is_analysed_and_another_ones_fader_leaves_it() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = tone(dir.path()) else {
        return;
    };
    let (mut doc, comp_id, rows) = doc_with_audio_layers(&path, 2);
    let kept = |doc: &lumit_core::model::Document, layer: Uuid, low: f64, high: f64| {
        let doc = Arc::new(doc.clone());
        let comp = doc.comp(comp_id).unwrap();
        let tap = DocumentAudio::new(&doc, comp, 0.5);
        with_cached_audio(|| tap.band_track(&want(layer, low, high))).map(|t| t.db)
    };
    assert!(kept(&doc, rows[0], 20.0, 20_000.0).is_none());
    {
        let doc = Arc::new(doc.clone());
        let comp = doc.comp(comp_id).unwrap();
        let tap = DocumentAudio::new(&doc, comp, 0.5);
        let all = tap.band_track(&want(rows[0], 20.0, 20_000.0)).unwrap();
        assert!(all.db.iter().copied().fold(f32::MIN, f32::max) > -40.0);
        assert!(all.db.len() < 110, "one second of sound, not five of comp");
    }
    assert!(kept(&doc, rows[0], 20.0, 20_000.0).is_some());
    assert!(
        kept(&doc, rows[0], 40.0, 120.0).is_some(),
        "another range reads no sound"
    );
    assert!(kept(&doc, rows[1], 20.0, 20_000.0).is_none());

    let half = lumit_core::anim::Property::fixed(-6.0);
    doc.comp_mut(comp_id).unwrap().layers[1].volume_db = half.clone();
    assert!(kept(&doc, rows[0], 20.0, 20_000.0).is_some());
    doc.comp_mut(comp_id).unwrap().layers[0].volume_db = half;
    assert!(kept(&doc, rows[0], 20.0, 20_000.0).is_none());
}

#[test]
fn a_bus_is_heard_as_what_is_routed_and_sent_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = tone(dir.path()) else {
        return;
    };
    let (mut doc, comp_id, rows) = doc_with_audio_layers(&path, 2);
    let mut bus = doc.comp(comp_id).unwrap().layers[1].clone();
    bus.id = Uuid::now_v7();
    bus.kind = lumit_core::model::LayerKind::Null;
    let bus_id = bus.id;
    let loudest = |doc: &lumit_core::model::Document, layer: Uuid| {
        let doc = Arc::new(doc.clone());
        let comp = doc.comp(comp_id).unwrap();
        let track = DocumentAudio::new(&doc, comp, 0.5).band_track(&want(layer, 20.0, 20_000.0))?;
        Some(track.db.iter().copied().fold(f32::MIN, f32::max))
    };
    let named = |doc: &lumit_core::model::Document| {
        let doc = Arc::new(doc.clone());
        super::super::heard_fingerprint(&doc, doc.comp(comp_id).unwrap(), Some(bus_id))
    };
    doc.comp_mut(comp_id).unwrap().layers.push(bus);
    assert_eq!(loudest(&doc, bus_id), None);
    let apart = named(&doc);

    let layers = |doc: &mut lumit_core::model::Document, edit: &dyn Fn(&mut [_])| {
        edit(&mut doc.comp_mut(comp_id).unwrap().layers);
    };
    layers(&mut doc, &|l: &mut [lumit_core::model::Layer]| {
        l[0].audio_routes.output = Some(bus_id);
    });
    let whole = loudest(&doc, rows[0]).unwrap();
    assert!((loudest(&doc, bus_id).unwrap() - whole).abs() < 0.01);
    assert_ne!(named(&doc), apart);

    layers(&mut doc, &|l: &mut [lumit_core::model::Layer]| {
        l[0].audio_routes.output = None;
        l[0].audio_routes.sends = vec![lumit_core::routes::AudioSend {
            bus: bus_id,
            level_db: lumit_core::anim::Property::fixed(-6.0),
            pre: true,
            muted: false,
        }];
        l[0].volume_db = lumit_core::anim::Property::fixed(-20.0);
        l[2].volume_db = lumit_core::anim::Property::fixed(-4.0);
    });
    let heard = loudest(&doc, bus_id).unwrap();
    assert!((heard - (whole - 10.0)).abs() < 0.1, "{heard} of {whole}");

    layers(&mut doc, &|l: &mut [lumit_core::model::Layer]| {
        l[0].audio_routes = lumit_core::routes::AudioRoutes {
            output: Some(bus_id),
            ..Default::default()
        };
        l[2].effects = vec![lumit_core::fx::builtins::instantiate("audio_gain").unwrap()];
    });
    let behind = loudest(&doc, rows[0]).unwrap();
    assert!((behind - (whole - 20.0)).abs() < 0.1, "{behind} of {whole}");
    assert!((loudest(&doc, bus_id).unwrap() - (whole - 24.0)).abs() < 0.1);

    layers(&mut doc, &|l: &mut [lumit_core::model::Layer]| {
        l[2].switches.audible = false;
        l[1].switches.solo = true;
    });
    assert!((loudest(&doc, bus_id).unwrap() - (whole - 24.0)).abs() < 0.1);
    layers(&mut doc, &|l: &mut [lumit_core::model::Layer]| {
        l[2].effects.clear()
    });
    assert!((loudest(&doc, bus_id).unwrap() - (whole - 24.0)).abs() < 0.1);
}

#[test]
fn a_named_layer_is_heard_while_muted_and_its_fader_renames_the_frame() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = tone(dir.path()) else {
        return;
    };
    let (mut doc, comp_id, rows) = doc_with_audio_layers(&path, 1);
    let told = |doc: &lumit_core::model::Document| {
        let doc = Arc::new(doc.clone());
        let comp = doc.comp(comp_id).unwrap();
        let track = DocumentAudio::new(&doc, comp, 0.5).band_track(&want(rows[0], 20.0, 20_000.0));
        let loudest = track.map(|t| t.db.iter().copied().fold(f32::MIN, f32::max));
        let name = super::super::heard_fingerprint(&doc, comp, Some(rows[0]));
        (loudest.unwrap_or(f32::MIN), name)
    };
    let (loud, _) = told(&doc);
    doc.comp_mut(comp_id).unwrap().layers[0].switches.audible = false;
    let (muted, name) = told(&doc);
    assert_eq!(muted, loud);
    doc.comp_mut(comp_id).unwrap().layers[0].volume_db = lumit_core::anim::Property::fixed(-6.0);
    let (quieter, renamed) = told(&doc);
    assert!(quieter < loud - 3.0, "{quieter} {loud}");
    assert_ne!(renamed, name);
}

#[test]
fn a_stopped_listen_goes_on_and_hears_the_same_with_audio_effects_or_without() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = tone(dir.path()) else {
        return;
    };
    let (mut doc, comp_id, _) = doc_with_audio_layers(&path, 2);
    let late = &mut doc.comp_mut(comp_id).unwrap().layers[1];
    let at = |s: i64| lumit_core::time::CompTime(lumit_core::time::Rational::new(s, 1).unwrap());
    (late.in_point, late.out_point, late.start_offset) = (at(3), at(4), at(3));
    let mut turned = doc.clone();
    turned.comp_mut(comp_id).unwrap().layers[0].effects =
        vec![lumit_core::fx::builtins::instantiate("audio_gain").unwrap()];
    for doc in [doc, turned] {
        stopped(&Arc::new(doc), comp_id);
    }
}

fn stopped(doc: &Arc<lumit_core::model::Document>, comp_id: Uuid) {
    let tap = DocumentAudio::new(doc, doc.comp(comp_id).unwrap(), 0.5);
    let (_, jobs) = tap.strip_of(None, None);
    let mut whole = tap.ear(&jobs).unwrap();
    assert!(tap.hear(&mut whole, (None, None), &jobs));

    let mut stops = 0;
    let heard = loop {
        let asked = std::cell::Cell::new(false);
        let _scope = crate::cancel::Scope::when(Box::new(move || asked.replace(true)));
        if let Some(heard) = tap.heard(None, None) {
            break heard;
        }
        stops += 1;
        assert!(stops < 20, "every try gets further");
    };
    assert!(stops > 0);
    let all = |grid: &BandSpectrogram| grid.track_db(20.0, 20_000.0);
    assert_eq!(all(&heard.grid), all(&whole.listener.finish()));
}
