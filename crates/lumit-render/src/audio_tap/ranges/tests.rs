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
