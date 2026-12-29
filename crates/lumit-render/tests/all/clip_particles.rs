#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::smoke_end_to_end::{project, walked_alone, BAKES};
use lumit_core::anim::Property;
use lumit_core::fx::builtins::instantiate;
use lumit_core::model::{ColourDepth, Document, EffectInstance, EffectValue, LayerKind};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::Rational;
use lumit_render::sim::{bake, phys_box};
use lumit_render::track::{progress, Progress};
use std::sync::Arc;
use uuid::Uuid;

fn set(e: &mut EffectInstance, id: &str, value: EffectValue) {
    e.params.iter_mut().find(|p| p.id == id).unwrap().value = value;
}

fn on_a_clip(doc: &Arc<Document>, comp: Uuid) -> Arc<Document> {
    let mut doc = Document::clone(doc);
    for l in &mut doc.comp_mut(comp).unwrap().layers {
        let LayerKind::Solid { def } = l.kind else {
            continue;
        };
        let (from, to) = (Rational::ZERO, l.out_point.0);
        let mut clip = Clip::new(ClipSource::Solid(def), from, to, from, to);
        clip.effects = std::mem::take(&mut l.effects);
        l.kind = LayerKind::Sequence {
            clips: vec![clip].into(),
        };
    }
    Arc::new(doc)
}

fn cut_at(doc: &Arc<Document>, comp: Uuid, at: Rational) -> Arc<Document> {
    let mut doc = Document::clone(doc);
    for l in &mut doc.comp_mut(comp).unwrap().layers {
        let LayerKind::Sequence { clips } = &l.kind else {
            continue;
        };
        let mut first = clips[0].clone();
        let mut second = first.clone();
        let rest = first.place_duration.checked_sub(at).unwrap();
        (first.source_out, first.place_duration) = (at, at);
        second.id = Uuid::now_v7();
        (second.source_in, second.place_start, second.place_duration) = (at, at, rest);
        for e in &mut second.effects {
            e.id = Uuid::now_v7();
        }
        l.kind = LayerKind::Sequence {
            clips: vec![first, second].into(),
        };
    }
    Arc::new(doc)
}

fn with(e: EffectInstance, three_d: bool) -> (Arc<Document>, Uuid) {
    let (doc, comp, _, _) = project(ColourDepth::Sixteen, 2);
    let mut doc = Document::clone(&doc);
    let layer = &mut doc.comp_mut(comp).unwrap().layers[0];
    layer.effects = vec![e];
    layer.switches.three_d = three_d;
    (Arc::new(doc), comp)
}

fn particles(in_scene: bool) -> EffectInstance {
    let mut e = instantiate("particulate").unwrap();
    for (id, v) in [
        ("emitter_position_x", 80.0),
        ("emitter_position_y", 85.0),
        ("physical_rate", 400.0),
        ("particle_life", 3.0),
        ("particle_speed", 90.0),
        ("particle_size", 8.0),
        ("brightness", 0.0),
    ] {
        set(&mut e, id, EffectValue::Float(Property::fixed(v)));
    }
    set(&mut e, "in_scene", EffectValue::Bool(in_scene));
    e
}

fn drew(rgba: &[u8]) -> bool {
    rgba.chunks_exact(4).any(|p| p[0] > 20)
}

#[test]
fn an_effect_with_a_life_of_its_own_is_the_same_on_a_clip() {
    let (smoke, comp, layer, effect) = project(ColourDepth::Sixteen, 2);
    let mut scenes = vec![("smoke", (smoke.clone(), comp))];
    scenes.push(("cloud", with(instantiate("cloud").unwrap(), true)));
    scenes.push(("particles in the scene", with(particles(true), true)));
    scenes.push(("particles on the layer", with(particles(false), false)));
    for (name, (doc, comp)) in scenes {
        let Some(own) = walked_alone(&doc, comp, 40) else {
            lumit_gpu::no_adapter();
            return;
        };
        assert!(drew(&own), "{name} drew on a layer");
        let worn = on_a_clip(&doc, comp);
        assert!(walked_alone(&worn, comp, 40).unwrap() == own, "{name}");
        let cut = cut_at(&worn, comp, Rational::new(1, 2).unwrap());
        assert!(
            walked_alone(&cut, comp, 40).unwrap() == own,
            "{name} carries on past a cut"
        );
    }
    let worn = on_a_clip(&smoke, comp);
    let corners = phys_box::shown(&worn, comp, layer, 40);
    assert!(corners.comp(comp).unwrap().layers[0].effects[0].id == effect);
}

#[test]
fn a_force_on_a_clip_pushes_what_it_pushes_from_a_layer() {
    let (alone, comp) = with(particles(true), true);
    let mut doc = Document::clone(&alone);
    let c = doc.comp_mut(comp).unwrap();
    let mut pusher = c.layers[0].clone();
    pusher.id = Uuid::now_v7();
    pusher.effects = vec![instantiate("force").unwrap()];
    c.layers.push(pusher);
    let doc = Arc::new(doc);
    let Some(pushed) = walked_alone(&doc, comp, 40) else {
        lumit_gpu::no_adapter();
        return;
    };
    assert!(walked_alone(&alone, comp, 40).unwrap() != pushed);
    assert!(walked_alone(&on_a_clip(&doc, comp), comp, 40).unwrap() == pushed);
}

#[test]
fn particles_on_a_clip_have_their_handles() {
    let mut e = particles(true);
    set(&mut e, "emitter_shape", EffectValue::Choice(3));
    let (doc, comp) = with(e, true);
    let l = &doc.comp(comp).unwrap().layers[0];
    let (layer, effect) = (l.id, l.effects[0].id);
    let worn = on_a_clip(&doc, comp);
    let grips = |doc: &Arc<Document>| {
        let (w, flat) = phys_box::wires(doc, comp, layer, effect, 40).unwrap();
        (w.handles.iter().map(|h| h.at).collect::<Vec<_>>(), flat)
    };
    assert_eq!(grips(&worn), grips(&doc));
    let boxes = phys_box::corners(&worn, comp, layer, 40);
    assert!(!boxes.is_empty());
    assert_eq!(boxes, phys_box::corners(&doc, comp, layer, 40));
    assert_eq!(phys_box::owners(&worn, comp, layer, 40), vec![effect]);
}

#[test]
fn smoke_on_a_clip_bakes_and_is_read_back() {
    let _alone = BAKES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (doc, comp, layer, effect) = project(ColourDepth::Sixteen, 2);
    let doc = on_a_clip(&doc, comp);
    let Some(walked) = walked_alone(&doc, comp, 44) else {
        lumit_gpu::no_adapter();
        return;
    };
    let _alone = crate::BAKE_FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let folder = tempfile::tempdir().unwrap();
    bake::set_root(Some(folder.path().to_path_buf()));
    let asked = bake::press(Arc::clone(&doc), comp, layer, effect);
    assert!(matches!(asked, lumit_render::track::Requested::Started));
    loop {
        match progress(effect) {
            Some(Progress::Done) => break,
            Some(Progress::Failed(why)) => panic!("the bake failed: {why:?}"),
            _ => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
    assert_eq!(bake::status(&doc, comp, layer, effect), Some((60, 60)));
    use std::sync::atomic::Ordering;
    lumit_render::sim::clear_kept();
    lumit_render::sim::let_go();
    let reads = bake::READS.load(Ordering::Relaxed);
    let baked = walked_alone(&doc, comp, 44).unwrap();
    assert!(
        bake::READS.load(Ordering::Relaxed) > reads,
        "the frame came off the bake"
    );
    assert!(baked == walked);
    bake::set_root(None);
}
