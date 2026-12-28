use super::*;
use lumit_core::roto::ROTO_BRUSH;
use lumit_core::sequence::{Clip, ClipSource};

fn worn(name: &str) -> EffectInstance {
    let mut fx = lumit_core::fx::builtins::instantiate(name).expect("built in");
    if name == ROTO_BRUSH {
        fx.roto = Some(lumit_core::roto::RotoBlock {
            base_frame: Some(0),
            ..Default::default()
        });
    }
    fx
}

fn cut_row(media: Uuid, other: Option<Uuid>) -> (Document, Vec<Uuid>) {
    let (mut doc, mut comp) = linked_document(media);
    let mut row = comp.layers.pop().expect("the shot");
    let clip = |item, from: i64| {
        let at = |n| lumit_core::time::Rational::new(n, 1).unwrap();
        Clip::new(ClipSource::Footage(item), at(0), at(1), at(from), at(1))
    };
    let mut clips = vec![clip(media, 0), clip(other.unwrap_or(media), 1)];
    clips[1].effects = vec![
        worn(lumit_core::planes::REMOVE_BACKGROUND),
        worn(PLANAR_TRACK),
    ];
    row.effects = vec![
        worn(lumit_core::planes::DEPTH),
        worn(ROTO_BRUSH),
        worn(CAMERA_TRACK),
    ];
    let ids = row.effects.iter().chain(&clips[1].effects);
    let ids = ids.map(|e| e.id).collect();
    row.kind = LayerKind::Sequence {
        clips: clips.into(),
    };
    comp.layers = vec![row];
    doc.items
        .retain(|i| !matches!(i, ProjectItem::Composition(_)));
    doc.items.push(ProjectItem::Composition(comp.into()));
    online(&mut doc, media, "cut-row");
    (doc, ids)
}

#[test]
fn a_row_of_clips_reads_its_analyses_back() {
    let media = Uuid::now_v7();
    let (doc, ids) = cut_row(media, None);
    let planes: Vec<_> = crate::planes::warm_jobs(&doc)
        .iter()
        .map(|job| job.instance)
        .collect();
    assert_eq!(
        planes,
        [ids[0], ids[3]],
        "the row's depth, the clip's matte"
    );
    let brushes: Vec<_> = crate::roto::warm_jobs(&doc)
        .iter()
        .map(|job| job.instance)
        .collect();
    assert_eq!(brushes, [ids[1]]);
    let tracks: Vec<_> = warm_jobs(&doc).iter().map(|job| job.media).collect();
    assert_eq!(tracks, [media, ids[4]], "the row's camera, the clip's quad");
}

#[test]
fn a_small_comp_is_analysed_at_its_own_size() {
    let (_, mut comp) = linked_document(Uuid::now_v7());
    (comp.width, comp.height) = (320, 180);
    assert_eq!(analysis_scale(&comp), 1.0);
    (comp.width, comp.height) = (1920, 1080);
    assert_eq!(analysis_scale(&comp), 0.5);
}
