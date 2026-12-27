#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use crate::{fixtures, open, save, JournalFile};
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    use lumit_core::mask::Mask;
    use lumit_core::model::{LayerKind, ProjectItem, TransformProp};
    use lumit_core::ops::Op;
    use lumit_core::shape::modifier::{ModifierKind, ShapeEntry, ShapeGroup, ShapeModifier};
    use lumit_core::time::Rational;
    use std::sync::Arc;

    #[test]
    fn numbers_that_are_not_finite_still_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.lum");
        let mut doc = fixtures::stress_document(&fixtures::StressParams::TINY);
        let comp = doc
            .items
            .iter_mut()
            .find_map(|item| match item {
                ProjectItem::Composition(comp) if comp.layers.len() > 1 => Some(comp),
                _ => None,
            })
            .unwrap();
        let comp = Arc::make_mut(comp);
        comp.layers[0].transform.opacity.animation = Animation::Static(f64::NAN);
        comp.layers[1].transform.rotation.animation = Animation::Static(f64::INFINITY);
        let key = |time| Keyframe {
            time: Rational::new(time, 1).unwrap(),
            value: f64::NAN,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let mut mask = Mask::rectangle(0.0, 0.0, 10.0, 10.0);
        mask.feather.animation = Animation::Static(f64::NAN);
        mask.opacity.animation = Animation::Keyframed(vec![key(0), key(1)]);
        comp.layers[0].masks = vec![mask];
        let repeat = serde_json::json!({
            "id": "00000000-0000-0000-0000-000000000001",
            "name": "Repeater",
            "modifier": "repeat",
            "copies": 3.0,
        });
        let mut repeat: ShapeModifier = serde_json::from_value(repeat).unwrap();
        let ModifierKind::Repeat(repeater) = &mut repeat.kind else {
            panic!("a repeater");
        };
        repeater.rotation.animation = Animation::Static(f64::NAN);
        let group = ShapeGroup::new("Group", vec![ShapeEntry::Modifier(repeat)]);
        let contents = vec![ShapeEntry::Group(group)];
        comp.layers[0].kind = LayerKind::Shape { contents };
        let (id, layer) = (comp.id, comp.layers[1].id);
        save(&doc, &path).unwrap();
        let (back, _) = open(&path).unwrap();
        let layers = &back.comp(id).unwrap().layers;
        let zero = Animation::Static(0.0);
        assert_eq!(layers[0].transform.opacity.animation, zero);
        assert_eq!(layers[1].transform.rotation.animation, zero);
        assert_eq!(layers[0].masks[0].feather.animation, zero);
        assert_eq!(layers[0].masks[0].opacity.value_at(0.5), 0.0);
        let LayerKind::Shape { contents } = &layers[0].kind else {
            panic!("a shape layer");
        };
        let [ShapeEntry::Group(group)] = &contents[..] else {
            panic!("a group");
        };
        let [ShapeEntry::Modifier(repeat)] = &group.entries[..] else {
            panic!("a modifier");
        };
        let ModifierKind::Repeat(repeater) = &repeat.kind else {
            panic!("a repeater");
        };
        assert_eq!(repeater.rotation.animation, zero);
        assert_eq!(repeater.copies.animation, Animation::Static(3.0));

        let journal = JournalFile::at_path(dir.path().join("edit.journal"));
        for value in [f64::NAN, 7.0] {
            journal
                .append(&Op::SetTransformProperty {
                    comp: id,
                    layer,
                    prop: TransformProp::Rotation,
                    animation: Animation::Static(value),
                })
                .unwrap();
        }
        assert_eq!(journal.read().unwrap().len(), 2);
    }
}
