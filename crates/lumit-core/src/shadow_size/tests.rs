use super::*;
use crate::anim::{Keyframe, Property, SideInterp};
use crate::edits::{base_layer, new_comp_ops, CompSettings};
use crate::model::{LinearColour, ProjectItem, SolidDef, TransformGroup};
use crate::ops::{apply, Op};
use crate::time::{CompTime, Rational};

fn at(seconds: i64) -> Rational {
    Rational::new(seconds, 1).unwrap()
}

fn comp(doc: &mut Document) -> Uuid {
    let settings = CompSettings {
        width: 1920,
        height: 1080,
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(doc, settings, None);
    for op in &ops {
        apply(doc, op).unwrap();
    }
    comp
}

fn solid(doc: &mut Document, size: u32) -> LayerKind {
    let id = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id,
        name: "Card".into(),
        colour: LinearColour([0.3, 0.3, 0.3, 1.0]),
        width: size,
        height: size,
        extra: serde_json::Map::new(),
    }));
    LayerKind::Solid { def: id }
}

fn caster(kind: LayerKind) -> Layer {
    let mut layer = base_layer("Card".into(), kind, at(10), TransformGroup::default());
    layer.switches.three_d = true;
    layer.transform.material.casts_shadows = ShadowMode::On;
    layer
}

fn put(doc: &mut Document, comp: Uuid, layers: Vec<Layer>) {
    for layer in layers {
        let op = Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(layer),
        };
        apply(doc, &op).unwrap();
    }
}

fn found(count: usize, size: u32, change: impl Fn(usize, &mut Layer)) -> Option<[u32; 2]> {
    found_at(1.0, count, size, change)
}

fn found_at(
    t: f64,
    count: usize,
    size: u32,
    change: impl Fn(usize, &mut Layer),
) -> Option<[u32; 2]> {
    let mut doc = Document::new();
    let (id, card) = (comp(&mut doc), solid(&mut doc, size));
    let made = |i| {
        let mut layer = caster(card.clone());
        change(i, &mut layer);
        layer
    };
    put(&mut doc, id, (0..count).map(made).collect());
    let doc = Arc::new(doc);
    sides(&doc, doc.comp(id).unwrap(), t)
}

#[test]
fn only_a_comp_with_a_seventeenth_caster_at_once_has_a_size() {
    assert_eq!(found(16, 100, |_, _| ()), None);
    assert_eq!(found(17, 100, |_, _| ()), Some([256, 256]));
    let in_turn = |i: usize, l: &mut Layer| {
        let half = CompTime(at(5));
        if i < 16 {
            l.out_point = half;
        } else {
            l.in_point = half;
        }
    };
    assert_eq!(found(32, 100, in_turn), None);
    let one_more = |i: usize, l: &mut Layer| {
        in_turn(i, l);
        if i == 20 {
            l.in_point = CompTime(at(4));
        }
    };
    assert_eq!(found(32, 100, one_more), Some([256, 256]));
}

#[test]
fn a_layer_that_never_casts_a_picture_is_not_counted() {
    for change in [
        |l: &mut Layer| l.switches.visible = false,
        |l: &mut Layer| l.transform.material.casts_shadows = ShadowMode::Off,
        |l: &mut Layer| l.switches.three_d = false,
        |l: &mut Layer| l.audio_only = true,
        |l: &mut Layer| l.adjustment = true,
    ] {
        let last = |i: usize, l: &mut Layer| {
            if i == 16 {
                change(l);
            }
        };
        assert_eq!(found(17, 100, last), None);
    }
}

#[test]
fn a_layer_of_points_in_the_scene_casts_as_a_card_with_its_effects_off() {
    let points = |fx: bool| {
        move |_: usize, l: &mut Layer| {
            l.effects =
                vec![crate::fx::builtins::instantiate(crate::planes::DEPTH_POINTS).unwrap()];
            l.switches.fx = fx;
        }
    };
    assert_eq!(found(17, 100, points(true)), None);
    assert_eq!(found(17, 100, points(false)), Some([1024, 1024]));
}

#[test]
fn the_busiest_moment_sets_how_far_the_size_comes_down() {
    let through = |_: usize, l: &mut Layer| {
        l.transform.material.light_transmission = Property::fixed(50.0);
    };
    assert_eq!(found(96, 1920, |_, _| ()), Some([1024, 1024]));
    assert_eq!(found(97, 1920, |_, _| ()), Some([1024, 512]));
    assert_eq!(found(288, 1920, |_, _| ()), Some([1024, 512]));
    assert_eq!(found(289, 1920, |_, _| ()), Some([512, 512]));
    assert_eq!(found(72, 1920, through), Some([1024, 512]));
    assert_eq!(found(73, 1920, through), Some([512, 512]));
    let apart = |i: usize, l: &mut Layer| l.switches.three_d = i.is_multiple_of(2);
    assert_eq!(found(200, 1920, apart), Some([512, 512]));
}

#[test]
fn a_size_lasts_until_no_caster_is_left_on_screen() {
    let cut = |i: usize, l: &mut Layer| {
        if i < 10 {
            l.out_point = CompTime(at(4));
        } else {
            l.in_point = CompTime(at(4));
        }
    };
    assert_eq!(found_at(3.9, 400, 1920, cut), None);
    assert_eq!(found_at(4.0, 400, 1920, cut), Some([512, 256]));
    let held = |i: usize, l: &mut Layer| {
        if i > 0 {
            cut(i, l);
        }
    };
    for t in [0.0, 3.9, 4.0, 9.0] {
        assert_eq!(found_at(t, 400, 1920, held), Some([512, 256]));
    }
}

#[test]
fn an_edit_works_the_size_out_again() {
    let mut doc = Document::new();
    let (id, card) = (comp(&mut doc), solid(&mut doc, 100));
    put(
        &mut doc,
        id,
        (0..17).map(|_| caster(card.clone())).collect(),
    );
    let mut doc = Arc::new(doc);
    let size = |doc: &Arc<Document>| sides(doc, doc.comp(id).unwrap(), 1.0);
    assert_eq!(size(&doc), Some([256, 256]));
    let layers = &mut Arc::make_mut(&mut doc).comp_mut(id).unwrap().layers;
    layers[0].switches.visible = false;
    assert_eq!(size(&doc), None);
}

#[test]
fn a_collapsed_comp_counts_every_layer_it_holds() {
    let mut doc = Document::new();
    let (outer, inner) = (comp(&mut doc), comp(&mut doc));
    let card = solid(&mut doc, 100);
    let cards = (0..9).map(|_| caster(card.clone())).collect();
    put(&mut doc, inner, cards);
    let mut held = caster(LayerKind::Precomp { comp: inner });
    let count = |doc: &Document, held: &Layer| {
        let mut doc = doc.clone();
        let mut other = held.clone();
        other.id = Uuid::now_v7();
        put(&mut doc, outer, vec![held.clone(), other]);
        let doc = Arc::new(doc);
        sides(&doc, doc.comp(outer).unwrap(), 1.0)
    };
    assert_eq!(count(&doc, &held), None);
    held.switches.collapse = true;
    assert_eq!(count(&doc, &held), Some([256, 256]));
    let clip = Clip::new(ClipSource::Comp(inner), at(0), at(4), at(0), at(4));
    let row = |clip: &Clip| {
        let mut row = held.clone();
        row.kind = LayerKind::Sequence {
            clips: vec![clip.clone()].into(),
        };
        row
    };
    assert_eq!(count(&doc, &row(&clip)), Some([1024, 1024]));
    let mut faint = clip.clone();
    faint.opacity = 0.5;
    assert_eq!(count(&doc, &row(&faint)), None);
    let key = |seconds, value| Keyframe {
        time: at(seconds),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    held.transform.opacity.animation = Animation::Keyframed(vec![key(0, 0.0), key(5, 100.0)]);
    assert_eq!(count(&doc, &held), Some([1024, 1024]));
}
