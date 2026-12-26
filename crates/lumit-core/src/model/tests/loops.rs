use super::*;
use crate::ops::{apply, Op, OpError};
use crate::sequence::{Clip, ClipSource};

fn clip(comp: Uuid) -> Clip {
    let second = Rational::new(1, 1).unwrap();
    Clip::new(
        ClipSource::Comp(comp),
        Rational::ZERO,
        second,
        Rational::ZERO,
        second,
    )
}

#[test]
fn a_project_that_already_loops_still_takes_other_edits() {
    let (mut a, mut b) = (bare_comp("A"), bare_comp("B"));
    let mut row = bare_layer(LayerKind::Null);
    row.kind = LayerKind::Sequence {
        clips: vec![clip(b.id)].into(),
    };
    let (a_id, b_id, row_id) = (a.id, b.id, row.id);
    a.layers.push(row);
    b.layers.push(bare_layer(LayerKind::Precomp { comp: a.id }));
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(a.into()));
    doc.items.push(ProjectItem::Composition(b.into()));

    let mut later = clip(b_id);
    later.place_start = Rational::new(2, 1).unwrap();
    let set = |clips| Op::SetSequenceClips {
        comp: a_id,
        layer: row_id,
        clips,
    };
    apply(&mut doc, &set(vec![later.clone()])).unwrap();
    assert!(matches!(
        apply(&mut doc, &set(vec![later, clip(a_id)])),
        Err(OpError::NestingLoop)
    ));
}

#[test]
fn every_grade_version_is_among_a_compositions_effects() {
    let versions = || {
        let version = |name: &str| crate::grade::versions::GradeVersion {
            id: Uuid::now_v7(),
            name: name.into(),
            effects: vec![crate::fx::builtins::instantiate("blur").unwrap()],
            places: vec![0],
        };
        let versions = vec![version("Warm"), version("Cold")];
        Some(crate::grade::versions::GradeVersions {
            live: Uuid::now_v7(),
            versions,
        })
    };
    let mut comp = bare_comp("Main");
    let mut row = bare_layer(LayerKind::Null);
    row.grade_versions = versions();
    let mut graded = clip(Uuid::now_v7());
    graded.grade_versions = versions();
    row.kind = LayerKind::Sequence {
        clips: vec![graded].into(),
    };
    comp.layers.push(row);
    assert_eq!(comp.effects().count(), 4);
    assert_eq!(comp.effects_mut().count(), 4);
}
