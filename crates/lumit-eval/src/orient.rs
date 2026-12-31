//! What Orient and a curved motion path add to a frame's name. Nothing while
//! they are off, so every other key stays as it was. Towards camera adds only
//! its name, as the camera, the layer's place and its parents are in the key
//! already.

use super::feed_f64;
use lumit_core::anim::Property;
use lumit_core::model::TransformGroup;
use lumit_core::motion_path::position;
use lumit_core::orient::{direction, Orient};

pub(super) fn feed(
    h: &mut blake3::Hasher,
    tr: &TransformGroup,
    lt: f64,
    read: &dyn Fn(&Property) -> f64,
) {
    match tr.orient {
        Orient::Off => {}
        Orient::TowardsCamera => {
            h.update(b"orient-camera/");
        }
        Orient::AlongPath => {
            h.update(if tr.z_along_path {
                b"orient-path-z/".as_slice()
            } else {
                b"orient-path/"
            });
            let (x, y, z) = direction(tr, lt, false, read).unwrap_or((0.0, 0.0, 0.0));
            for v in [x, y, z] {
                feed_f64(h, v);
            }
        }
    }
    // A curved path puts the layer off the straight values the key holds.
    if !tr.motion_path.is_straight() {
        h.update(b"curved-path/");
        let (x, y, z) = position(tr, lt, false, &|p| p.value_at(lt));
        for v in [x, y, z] {
            feed_f64(h, v);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::{comp_frame_key, Quality, SourceStamper};
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::edits::{base_layer, new_comp_ops, CompSettings};
    use lumit_core::model::{Document, Layer, LayerKind};
    use lumit_core::ops::{apply, Op};
    use lumit_core::orient::Orient;
    use lumit_core::time::Rational;
    use std::sync::Arc;
    use uuid::Uuid;

    struct Nothing;
    impl SourceStamper for Nothing {
        fn stamp(&self, item: Uuid, _lt: f64, _native: bool) -> Option<(String, u64)> {
            Some((item.to_string(), 0))
        }
    }

    fn name(edit: impl Fn(&mut Layer)) -> Option<u128> {
        let mut doc = Document::new();
        let (id, ops) = new_comp_ops(&doc, CompSettings::default(), None);
        for op in &ops {
            apply(&mut doc, op).unwrap();
        }
        let duration = doc.comp(id).unwrap().duration.0;
        let mut layer = base_layer(
            "moving".into(),
            LayerKind::Solid {
                def: Uuid::from_u128(9),
            },
            duration,
            Default::default(),
        );
        layer.id = Uuid::from_u128(7);
        edit(&mut layer);
        let index = 0;
        apply(
            &mut doc,
            &Op::AddLayer {
                comp: id,
                index,
                layer: Box::new(layer),
            },
        )
        .unwrap();
        let doc = Arc::new(doc);
        let comp = doc.comp(id).unwrap().clone();
        comp_frame_key(&doc, &comp, 1.0, Quality::default(), &Nothing).map(|k| k.0)
    }

    fn through_100_at_one_second(from: f64, to: f64) -> Property {
        let key = |sec: i64, value: f64| Keyframe {
            time: Rational::new(sec, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let mut p = Property::fixed(0.0);
        p.animation = Animation::Keyframed(vec![key(0, from), key(2, to)]);
        p
    }

    #[test]
    fn the_way_a_layer_is_heading_names_the_frame() {
        let climbing = |l: &mut Layer| {
            l.transform.position_x = through_100_at_one_second(0.0, 200.0);
            l.transform.position_y = through_100_at_one_second(0.0, 200.0);
        };
        let falling = |l: &mut Layer| {
            l.transform.position_x = through_100_at_one_second(0.0, 200.0);
            l.transform.position_y = through_100_at_one_second(200.0, 0.0);
        };
        assert_eq!(name(climbing), name(falling));
        let on = |l: &mut Layer| l.transform.orient = Orient::AlongPath;
        let along = |path: &dyn Fn(&mut Layer)| {
            name(|l| {
                path(l);
                on(l);
            })
        };
        assert_ne!(along(&climbing), along(&falling));
        assert_ne!(along(&climbing), name(climbing));
    }

    #[test]
    fn the_way_an_expression_heads_names_the_frame() {
        let moved = |y: &'static str| {
            name(move |l| {
                l.transform.orient = Orient::AlongPath;
                l.transform.position_x.animation = Animation::Expression("time * 100.0".into());
                l.transform.position_y.animation = Animation::Expression(y.into());
            })
        };
        assert_ne!(moved("time * 100.0"), moved("200.0 - time * 100.0"));
        assert_eq!(moved("time * 100.0"), moved("time * 50.0 * 2.0"));
    }

    #[test]
    fn a_time_loops_source_moved_by_an_expression_names_the_frame() {
        use lumit_core::model::EffectValue;
        let looped = |x: &'static str| {
            let mut doc = Document::new();
            let (id, ops) = new_comp_ops(&doc, CompSettings::default(), None);
            for op in &ops {
                apply(&mut doc, op).unwrap();
            }
            let duration = doc.comp(id).unwrap().duration.0;
            let solid = |n: u128| {
                let kind = LayerKind::Solid {
                    def: Uuid::from_u128(9),
                };
                let mut l = base_layer("solid".into(), kind, duration, Default::default());
                l.id = Uuid::from_u128(n);
                l
            };
            let mut source = solid(7);
            source.switches.visible = false;
            source.transform.position_x.animation = Animation::Expression(x.into());
            let mut own = solid(8);
            let mut fx = lumit_core::fx::builtins::instantiate("time_loop").unwrap();
            fx.id = Uuid::from_u128(10);
            for p in &mut fx.params {
                if p.id == "source" {
                    p.value = EffectValue::Layer(Some(source.id));
                }
            }
            own.effects = vec![fx];
            doc.comp_mut(id).unwrap().layers = vec![source, own];
            let doc = Arc::new(doc);
            let comp = doc.comp(id).unwrap().clone();
            comp_frame_key(&doc, &comp, 0.4, Quality::default(), &Nothing).map(|k| k.0)
        };
        assert!(looped("time * 100.0").is_some());
        assert_ne!(looped("time * 100.0"), looped("time * 200.0"));
        assert_eq!(looped("time * 100.0"), looped("time * 50.0 * 2.0"));
    }
}
