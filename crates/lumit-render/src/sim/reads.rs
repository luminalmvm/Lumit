use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::points::stepped::Inputs;
use lumit_core::model::Document;
use lumit_gpu::fx::phys_pipes::PhysCollider;
use uuid::Uuid;

use super::still::Still;
use super::Source;

const KEPT: usize = 32;

struct At {
    doc: Weak<Document>,
    ids: [Uuid; 3],
    clone: (u32, u32),
    time: [u64; 3],
    lasting: bool,
}

fn ids(src: &Source<'_>) -> [Uuid; 3] {
    [src.comp.id, src.layer.id, src.inst.id]
}

impl At {
    fn of(src: &Source<'_>, time: [u64; 3], lasting: bool) -> Self {
        Self {
            doc: Arc::downgrade(src.doc),
            ids: ids(src),
            clone: src.clone,
            time,
            lasting,
        }
    }

    fn is(&self, src: &Source<'_>, time: [u64; 3]) -> bool {
        self.time == time
            && self.ids == ids(src)
            && self.clone == src.clone
            && self.doc.as_ptr() == Arc::as_ptr(src.doc)
    }
}

type Kept<T> = VecDeque<(At, Option<T>)>;

fn lasts<T>((at, _): &(At, Option<T>)) -> bool {
    at.lasting && at.doc.strong_count() > 0
}

type Cards = (Vec<PhysCollider>, Vec<u8>);

#[derive(Default)]
struct Reads {
    open: usize,
    still: Kept<Still>,
    keys: Kept<[u8; 32]>,
    inputs: Kept<Rc<Inputs>>,
    settings: Kept<Settings>,
    cards: Kept<Rc<Cards>>,
}

thread_local! {
    static READS: RefCell<Reads> = RefCell::default();
}

pub(super) struct Scope(());

#[must_use]
pub(super) fn scope() -> Scope {
    READS.with_borrow_mut(|r| r.open += 1);
    Scope(())
}

impl Drop for Scope {
    fn drop(&mut self) {
        READS.with_borrow_mut(|r| {
            r.open = r.open.saturating_sub(1);
            if r.open == 0 {
                r.still.retain(lasts);
                r.keys.retain(lasts);
                r.inputs.retain(lasts);
                r.settings.retain(lasts);
                r.cards.retain(lasts);
            }
        });
    }
}

fn once<T: Clone>(
    list: impl Fn(&mut Reads) -> &mut Kept<T>,
    src: &Source<'_>,
    (time, lasting): ([u64; 3], bool),
    make: impl FnOnce() -> Option<T>,
) -> Option<T> {
    let found = READS.with_borrow_mut(|r| {
        let mut kept = list(r).iter();
        kept.find(|(at, _)| at.is(src, time))
            .map(|(_, v)| v.clone())
    });
    if let Some(found) = found {
        return found;
    }
    let made = make();
    READS.with_borrow_mut(|r| {
        if r.open == 0 && !lasting {
            return;
        }
        let kept = list(r);
        kept.push_front((At::of(src, time, lasting), made.clone()));
        kept.truncate(KEPT);
    });
    made
}

const ALWAYS: ([u64; 3], bool) = ([0; 3], true);

fn still(src: &Source<'_>) -> Still {
    once(|r| &mut r.still, src, ALWAYS, || Some(Still::of(src))).unwrap_or_default()
}

pub(crate) fn key(src: &Source<'_>, make: impl FnOnce() -> [u8; 32]) -> [u8; 32] {
    let comp = src.doc.comp(src.comp.id);
    let own = comp.is_some_and(|c| std::ptr::eq(c, src.comp))
        && src.comp.layers.iter().any(|l| std::ptr::eq(l, src.layer))
        && src.layer.effects.iter().any(|e| std::ptr::eq(e, src.inst));
    if !own {
        return make();
    }
    once(|r| &mut r.keys, src, ALWAYS, || Some(make())).unwrap_or_default()
}

pub(super) fn inputs(src: &Source<'_>, lt: f64) -> Option<Rc<Inputs>> {
    let still = still(src);
    let time = if still.rows { 0 } else { lt.to_bits() };
    let make = || src.inputs(lt).map(Rc::new);
    once(|r| &mut r.inputs, src, ([time, 0, 0], still.lasting), make)
}

pub(super) fn settings(
    src: &Source<'_>,
    lt: f64,
    make: impl FnOnce() -> Option<Settings>,
) -> Option<Settings> {
    let still = still(src);
    let time = if still.settings { 0 } else { lt.to_bits() };
    let lasting = still.settings && still.lasting;
    once(|r| &mut r.settings, src, ([time, 0, 0], lasting), make)
}

pub(super) fn cards(src: &Source<'_>, [from, to, span]: [f64; 3]) -> Rc<Cards> {
    let make = || Some(Rc::new(super::colliders::cards(src, from, to, span)));
    let time = [from, to, span].map(f64::to_bits);
    once(|r| &mut r.cards, src, (time, false), make).unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::fx::drivers::NO_CLONE;
    use lumit_core::model::{EffectValue, LayerKind};
    use lumit_core::time::Rational;

    use super::*;

    fn changed(
        (doc, comp, layer, effect): (&Arc<Document>, Uuid, Uuid, Uuid),
        change: impl FnOnce(&mut lumit_core::model::Layer, usize),
    ) -> Arc<Document> {
        let mut out = (**doc).clone();
        let layers = &mut out.comp_mut(comp).unwrap().layers;
        let layer = layers.iter_mut().find(|l| l.id == layer).unwrap();
        let at = layer.effects.iter().position(|e| e.id == effect).unwrap();
        change(layer, at);
        Arc::new(out)
    }

    fn set(e: &mut lumit_core::model::EffectInstance, id: &str, value: EffectValue) {
        e.params.iter_mut().find(|p| p.id == id).unwrap().value = value;
    }

    fn keyed() -> EffectValue {
        let key = |seconds, value| Keyframe {
            time: Rational::new(seconds, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        EffectValue::Float(Property {
            animation: Animation::Keyframed(vec![key(0, 1.0), key(1, 9.0)]),
            ..Property::zero()
        })
    }

    #[test]
    fn keyed_rows_are_read_once_while_open_and_forgotten_after() {
        let (doc, comp, layer, [_, effect]) = super::super::phys_air::tests::document();
        let doc = changed((&doc, comp, layer, effect), |l, at| {
            set(&mut l.effects[at], "particle_speed", keyed());
        });
        let src = Source::find(&doc, comp, layer, effect, NO_CLONE).unwrap();
        assert_eq!(still(&src), Still::default());
        let read = |lt| inputs(&src, lt).unwrap();
        assert!(!Rc::ptr_eq(&read(0.5), &read(0.5)));
        let again = {
            let _outer = scope();
            let first = read(0.5);
            drop(scope());
            assert!(Rc::ptr_eq(&first, &read(0.5)));
            assert!(first.rows != read(0.25).rows);
            assert_eq!(first.rows, src.inputs(0.5).unwrap().rows);
            first
        };
        assert!(!Rc::ptr_eq(&again, &read(0.5)));
    }

    #[test]
    fn unkeyed_rows_are_read_once_a_document() {
        let (doc, comp, layer, [_, effect]) = super::super::phys_air::tests::document();
        let src = Source::find(&doc, comp, layer, effect, NO_CLONE).unwrap();
        let first = {
            let _open = scope();
            inputs(&src, 0.5).unwrap()
        };
        for lt in [0.0, 0.25, 7.0] {
            assert!(Rc::ptr_eq(&first, &inputs(&src, lt).unwrap()));
            let fresh = src.inputs(lt).unwrap();
            assert_eq!(first.rows, fresh.rows);
            assert_eq!(first.frame(), fresh.frame());
        }
        let twice = [0, 1].map(|_| super::super::phys::name_of(&src));
        let edited = changed((&doc, comp, layer, effect), |l, at| {
            let speed = EffectValue::Float(Property::fixed(3.0));
            set(&mut l.effects[at], "particle_speed", speed);
        });
        let next = Source::find(&edited, comp, layer, effect, NO_CLONE).unwrap();
        assert!(first.rows != inputs(&next, 0.5).unwrap().rows);
        assert_eq!(twice[0], twice[1]);
        assert_ne!(twice[0], super::super::phys::name_of(&next));
        let loose = Source {
            layer: next.layer,
            inst: next.inst,
            ..Source::find(&doc, comp, layer, effect, NO_CLONE).unwrap()
        };
        let apart = super::super::phys::name_of(&loose);
        assert_ne!(twice[0], apart, "another document's layer is named afresh");
        assert_eq!(twice[0], super::super::phys::name_of(&src));
    }

    #[test]
    fn rows_that_can_move_are_not_still() {
        type Change = fn(&mut lumit_core::model::Layer, usize);
        let (doc, comp, layer, [_, effect]) = super::super::phys_air::tests::document();
        let judged = |change: Change| {
            let doc = changed((&doc, comp, layer, effect), change);
            let src = Source::find(&doc, comp, layer, effect, NO_CLONE).unwrap();
            Still::of(&src)
        };
        let all = judged(|_, _| {});
        assert!(all.rows && all.settings && all.lasting);
        let moving: [Change; 3] = [
            |l, at| set(&mut l.effects[at], "particle_life", keyed()),
            |l, _| l.masks = vec![lumit_core::mask::Mask::ellipse(9.0, 9.0, 5.0, 5.0)],
            |l, _| {
                l.kind = LayerKind::Shape {
                    contents: Vec::new(),
                }
            },
        ];
        for change in moving {
            assert_eq!(judged(change), Still::default());
        }
        let forced = judged(|l, _| {
            let force = lumit_core::fx::builtins::instantiate("force").unwrap();
            l.effects.push(force);
        });
        assert!(forced.rows && !forced.settings);
        let sized = judged(|l, _| {
            l.kind = LayerKind::Footage {
                item: Uuid::now_v7(),
            }
        });
        assert!(sized.rows && !sized.lasting);
    }
}
