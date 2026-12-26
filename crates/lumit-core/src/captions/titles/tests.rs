use super::*;
use crate::captions::show::tests::{
    caption_layer, captions, comp, cue, holding, key, layer, s, word,
};

fn placed(t: &TransformGroup, (x, y): (f64, f64), at: f64) -> (f64, f64) {
    let v = |p: &Property| p.value_at(at);
    let (sin, cos) = v(&t.rotation).to_radians().sin_cos();
    let (x, y) = (
        (x - v(&t.anchor_x)) * v(&t.scale_x) / 100.0,
        (y - v(&t.anchor_y)) * v(&t.scale_y) / 100.0,
    );
    (
        v(&t.position_x) + x * cos - y * sin,
        v(&t.position_y) + x * sin + y * cos,
    )
}

fn turned() -> Layer {
    let mut row = caption_layer(captions(
        None,
        vec![cue(None, vec![word("Hi.", 1000, 2000)])],
    ));
    let t = &mut row.transform;
    for (p, v) in [
        (&mut t.anchor_x, 200.0),
        (&mut t.anchor_y, 30.0),
        (&mut t.position_x, 960.0),
        (&mut t.position_y, 999.0),
        (&mut t.scale_x, 150.0),
        (&mut t.scale_y, 150.0),
        (&mut t.rotation, 20.0),
    ] {
        *p = Property::fixed(v);
    }
    row
}

fn row_of(doc: &Document, comp: Uuid, id: Uuid) -> &Layer {
    let layers = &doc.comp(comp).unwrap().layers;
    layers.iter().find(|l| l.id == id).unwrap()
}

fn clips_of(row: &Layer) -> &[Clip] {
    match &row.kind {
        LayerKind::Sequence { clips } => clips,
        _ => panic!("not a row of clips"),
    }
}

#[test]
fn an_old_caption_layer_keeps_its_place_and_what_is_on_it() {
    let mut row = turned();
    row.transform.position_x.animation =
        crate::anim::Animation::Keyframed(vec![key(0, 960.0), key(4, 700.0)]);
    row.masks
        .push(crate::mask::Mask::rectangle(40.0, 10.0, 200.0, 40.0));
    let old = row.clone();
    let mut child = layer("Child", LayerKind::Null);
    child.parent = Some(row.id);
    child.transform.position_x = Property::fixed(40.0);
    child.transform.position_y = Property::fixed(10.0);
    let child_id = child.id;
    let main = comp("Main", vec![child, row]);
    let main_id = main.id;
    let mut doc = Document::clone(&holding(vec![main]));
    upgrade(&mut doc);

    let new = row_of(&doc, main_id, old.id);
    let clip = &clips_of(new)[0];
    let (text, _) = source(doc.comp(clip.source.id()).unwrap()).unwrap();
    let in_row = |p| placed(&text.transform, p, 0.0);
    let child = row_of(&doc, main_id, child_id);
    let vertex = new.masks[0].path.vertices[0].pos;
    let hung = (
        child.transform.position_x.value_at(0.0),
        child.transform.position_y.value_at(0.0),
    );
    for at in [0.0, 2.0, 4.0] {
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) < 1e-9;
        for p in [(0.0, 0.0), (400.0, 60.0), (40.0, 10.0)] {
            let was = placed(&old.transform, p, at);
            assert!(near(placed(&new.transform, in_row(p), at), was));
        }
        let was = placed(&old.transform, (40.0, 10.0), at);
        assert!(near(placed(&new.transform, vertex, at), was));
        assert!(near(placed(&new.transform, hung, at), was));
    }
}

#[test]
fn every_open_converts_captions_to_the_same_ids() {
    let doc = holding(vec![comp("Main", vec![turned()])]);
    let mut first = Document::clone(&doc);
    let mut again = Document::clone(&doc);
    upgrade(&mut first);
    upgrade(&mut again);
    assert_ne!(first, *doc);
    assert_eq!(first, again);
}

#[test]
fn a_followed_clip_used_twice_is_captioned_twice() {
    let item = Uuid::now_v7();
    let clip = |from, at| {
        Clip::new(
            ClipSource::Footage(item),
            s(from),
            s(from + 3000),
            s(at),
            s(3000),
        )
    };
    let talk = layer(
        "Talk",
        LayerKind::Sequence {
            clips: vec![clip(0, 0), clip(500, 6000)].into(),
        },
    );
    let words = vec![word("over", 1000, 1500), word("again", 1500, 2000)];
    let row = caption_layer(captions(Some(talk.id), vec![cue(Some(item), words)]));
    let id = row.id;
    let main = comp("Main", vec![row, talk]);
    let main_id = main.id;
    let mut doc = Document::clone(&holding(vec![main]));
    upgrade(&mut doc);
    let clips = clips_of(row_of(&doc, main_id, id));
    let spans: Vec<_> = clips
        .iter()
        .map(|c| (c.place_start, c.place_end()))
        .collect();
    assert_eq!(spans, [(s(1000), s(2000)), (s(6500), s(7500))]);
    let said = |clip: &Clip| {
        source(doc.comp(clip.source.id()).unwrap())
            .unwrap()
            .1
            .text
            .clone()
    };
    assert_eq!(
        [said(&clips[0]), said(&clips[1])],
        ["over again", "over again"]
    );
}

#[test]
fn captions_with_text_that_moves_stay_on_their_layer() {
    let mut row = turned();
    if let LayerKind::Text { document } = &mut row.kind {
        document.path_offset.animation =
            crate::anim::Animation::Keyframed(vec![key(0, 0.0), key(4, 50.0)]);
    }
    let doc = holding(vec![comp("Main", vec![row])]);
    let mut opened = Document::clone(&doc);
    upgrade(&mut opened);
    assert_eq!(opened, *doc);
}

#[test]
fn opening_keeps_words_outside_a_followed_layers_trim() {
    let item = Uuid::now_v7();
    let mut talk = layer("Talk", LayerKind::Footage { item });
    talk.out_point = CompTime(s(2000));
    let row = caption_layer(captions(
        Some(talk.id),
        vec![
            cue(Some(item), vec![word("Here", 1000, 1500)]),
            cue(Some(item), vec![word("Later", 3000, 3500)]),
        ],
    ));
    for layers in [vec![row.clone(), talk], vec![row]] {
        let doc = holding(vec![comp("Main", layers)]);
        let mut opened = Document::clone(&doc);
        upgrade(&mut opened);
        assert_eq!(opened, *doc);
    }
}
