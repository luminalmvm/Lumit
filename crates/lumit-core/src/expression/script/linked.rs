use std::cell::RefCell;
use std::sync::Arc;

use uuid::Uuid;

use super::{with_own_keys, Answer, Language, OwnKeys, Slot, FOR_ITS_HALF, READ_ITSELF};
use crate::anim::{evaluate, keys_kept_in, Property};
use crate::expression::budget::{charge, LIMIT, SPENT};
use crate::expression::point_row::one_point;
use crate::expression::{ahead, number_of, run_javascript, ExpressionContext};

pub(crate) fn own_at(
    extra: &serde_json::Map<String, serde_json::Value>,
    context: Option<&ExpressionContext>,
    t: f64,
) -> (Slot, Option<OwnKeys>) {
    let slot = Slot::read(extra);
    let Some(keys) = keys_kept_in(extra) else {
        return (slot, None);
    };
    let slot = evaluate(&keys, t).map_or(slot, |v| slot.with_own(v));
    let offset = context.map_or(0.0, |c| c.comp_time - t);
    (slot, Some(OwnKeys { keys, offset }))
}

#[derive(PartialEq)]
struct Place {
    comp: Option<Uuid>,
    layer: Option<Uuid>,
    comp_time: u64,
    t: u64,
    for_its_half: bool,
}

struct Row {
    property: *const Property,
    slot: Slot,
    keyed: bool,
    place: Option<Place>,
}

struct Run {
    row: Row,
    text: String,
    read_itself: bool,
    steps: u32,
    answer: Result<Answer, String>,
}

impl Run {
    fn is_also(&self, row: &Row, text: &str, context: Option<&ExpressionContext>) -> bool {
        let ran = &self.row;
        if row.slot.seed != ran.slot.seed || row.place != ran.place || text != self.text {
            return false;
        }
        if !self.read_itself {
            return true;
        }
        let (from, to) = ((ran.property, &ran.slot), (row.property, &row.slot));
        !ran.keyed && !row.keyed && context.is_some_and(|c| one_point(c, from, to))
    }
}

#[derive(Default)]
pub(super) struct LastRun(RefCell<Option<Box<Run>>>);

impl LastRun {
    pub(super) fn value(
        &self,
        property: &Property,
        text: &str,
        context: ExpressionContext,
        t: f64,
    ) -> f64 {
        let context = Arc::new(context);
        if Language::of(&property.extra) != Language::JavaScript {
            return super::super::evaluate_property_at(text, Some(context), &property.extra, t);
        }
        let (context, t, _restore) = ahead::taken(Some(context), t);
        let context = context.as_deref();
        let (slot, own) = own_at(&property.extra, context, t);
        let row = Row {
            property: std::ptr::from_ref(property),
            slot,
            keyed: own.is_some(),
            place: context.map(|c| Place {
                comp: c.comp,
                layer: c.layer,
                comp_time: c.comp_time.to_bits(),
                t: t.to_bits(),
                for_its_half: FOR_ITS_HALF.get(),
            }),
        };
        let shared = self.0.borrow().as_deref().and_then(|run| {
            let fits = SPENT.get().saturating_add(run.steps) <= LIMIT.get();
            let shares = fits && run.is_also(&row, text, context) && charge(run.steps);
            shares.then(|| number_of(&run.answer, slot))
        });
        if let Some(number) = shared {
            return number;
        }
        let (was, before) = (READ_ITSELF.replace(false), SPENT.get());
        let answer = with_own_keys(own, || run_javascript(text, context, slot, &[]));
        let run = Run {
            row,
            text: text.to_owned(),
            read_itself: READ_ITSELF.replace(was),
            steps: SPENT.get().saturating_sub(before),
            answer,
        };
        let number = number_of(&run.answer, slot);
        *self.0.borrow_mut() = Some(Box::new(run));
        number
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::anim::{Animation, Keyframe, SideInterp};
    use crate::edits::{new_comp_ops, null_layer, CompSettings};
    use crate::expression::{note_transform_point, within_steps};
    use crate::model::TransformProp::{PositionX, PositionY};
    use crate::model::{AxisMode, Document, Layer};
    use crate::time::Rational;

    fn doc_with(layers: usize, dress: impl Fn(usize, &mut Layer)) -> (Arc<Document>, Uuid) {
        let mut doc = Document::new();
        let (id, ops) = new_comp_ops(&doc, CompSettings::default(), None);
        for op in &ops {
            crate::ops::apply(&mut doc, op).unwrap();
        }
        let comp = doc.comp_mut(id).unwrap();
        for i in 0..layers {
            let mut layer = null_layer(comp);
            dress(i, &mut layer);
            comp.layers.push(layer);
        }
        (Arc::new(doc), id)
    }

    fn ramp(layer: &mut Layer) {
        let key = |seconds, value| Keyframe {
            time: Rational::new(seconds, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        layer.transform.position_x.animation =
            Animation::Keyframed(vec![key(0, 0.0), key(2, 100.0)]);
    }

    fn drive(layer: &mut Layer, x: &str, y: &str) {
        for (prop, text) in [(PositionX, x), (PositionY, y)] {
            let mut next = layer.prop(prop).unwrap().clone();
            next.set_animation(Animation::Expression(text.into()));
            next.set_expression_language(Language::JavaScript);
            note_transform_point(layer, prop, &mut next);
            *layer.prop_mut(prop).unwrap() = next;
        }
    }

    fn place((doc, comp): &(Arc<Document>, Uuid), layer: usize, t: f64) -> [f64; 2] {
        let layer = &doc.comp(*comp).unwrap().layers[layer];
        [PositionX, PositionY].map(|prop| {
            let context = ExpressionContext {
                document: doc.clone(),
                comp: Some(*comp),
                layer: Some(layer.id),
                comp_time: t,
                ..ExpressionContext::detached()
            };
            let property = layer.prop(prop).unwrap();
            property.value_at_with_context(t, Arc::new(context))
        })
    }

    #[test]
    fn a_chain_answers_and_gives_up_where_a_run_a_row_does() {
        let follow = "var p = thisComp.layer(index - 1).transform.position; \
                      p = p.valueAtTime(time - 0.1); [p[0] + 1, p[0] + p[1]]";
        let chain = |y: &str| {
            doc_with(12, |i, layer| match i {
                0 => ramp(layer),
                _ => drive(layer, follow, y),
            })
        };
        let (shared, apart) = (chain(follow), chain(&format!("{follow} ")));
        let mut gave_up = 0;
        for steps in [100, 1_000, 10_000, 100_000, 2_000_000] {
            for layer in 1..12 {
                let read = |doc| within_steps(steps, || place(doc, layer, 1.5));
                let (got, want) = (read(&shared), read(&apart));
                assert_eq!(got, want, "layer {layer} in {steps} steps");
                gave_up += usize::from(want == [960.0, 540.0]);
            }
        }
        assert!((5..40).contains(&gave_up), "{gave_up}");
    }

    #[test]
    fn a_point_that_reads_itself_reads_the_same_from_another_layer() {
        let read = "thisComp.layer(1).transform.position";
        for (text, keyed, axes) in [
            ("value + [1, 2]", true, AxisMode::Combined),
            ("loopOut()", true, AxisMode::Combined),
            ("value + 10", false, AxisMode::Separated),
            ("wiggle(5, 20)", false, AxisMode::Combined),
            ("[position[1], position[0]]", false, AxisMode::Combined),
        ] {
            let doc = doc_with(2, |i, layer| {
                if i == 1 {
                    return drive(layer, read, read);
                }
                if keyed {
                    ramp(layer);
                }
                layer.transform.axis_modes.position = axes;
                drive(layer, text, text);
            });
            assert_eq!(place(&doc, 1, 2.5), place(&doc, 0, 2.5), "{text}");
        }

        let below = "[transform.position[0], \
                      thisComp.layer(index - 1).transform.position[1] + 50]";
        let stack = doc_with(8, |i, layer| {
            layer.transform.position_x = Property::fixed(i as f64);
            if i > 0 {
                drive(layer, below, below);
            }
        });
        assert_eq!(place(&stack, 7, 0.0), [7.0, 890.0]);
    }

    fn faded(layers: usize, text: impl Fn(usize) -> Option<String>) -> (Arc<Document>, Uuid) {
        doc_with(layers, |i, layer| {
            if let Some(text) = text(i) {
                let opacity = &mut layer.transform.opacity;
                opacity.set_animation(Animation::Expression(text.as_str().into()));
                opacity.set_expression_language(Language::JavaScript);
            }
        })
    }

    fn opacity((doc, comp): &(Arc<Document>, Uuid), layer: usize) -> f64 {
        let layer = &doc.comp(*comp).unwrap().layers[layer];
        let context = ExpressionContext {
            document: doc.clone(),
            comp: Some(*comp),
            layer: Some(layer.id),
            comp_time: 1.0,
            ..ExpressionContext::detached()
        };
        let opacity = &layer.transform.opacity;
        opacity.value_at_with_context(1.0, Arc::new(context))
    }

    fn on_a_stack<T: Send + 'static>(bytes: usize, work: fn() -> T) -> T {
        let thread = std::thread::Builder::new().stack_size(bytes);
        thread.spawn(work).unwrap().join().unwrap()
    }

    #[test]
    fn reading_each_other_stops_before_the_stack_runs_out() {
        const CHILD: &str = "LUMIT_EXPRESSIONS_NESTED";
        if std::env::var_os(CHILD).is_some() {
            return on_a_stack(2 << 20, || {
                let pair = faded(2, |i| {
                    let other = 2 - i;
                    let read = format!("thisComp.layer({other}).transform.opacity + 1");
                    let wide =
                        |inner: String, _: i32| format!("Math.min(9999, Math.max(0, {inner}))");
                    Some((0..10).fold(read, wide))
                });
                assert!(opacity(&pair, 0).is_finite());

                let signs = "- ".repeat(80);
                let own = format!("function f(n) {{ return n > 0 ? {signs}f(n - 1) : 1 }} f(60)");
                let program = super::super::compile(&own).unwrap();
                let context = ExpressionContext::detached();
                let answer = super::super::run(&program, &context, Slot::default(), &[]);
                assert_eq!(answer, Err(crate::expression::budget::TOO_DEEP.to_owned()));
            });
        }
        let name = "expression::script::linked::tests::\
                    reading_each_other_stops_before_the_stack_runs_out";
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env(CHILD, "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
    }

    #[test]
    fn a_long_chain_answers_in_full_until_its_room_runs_out() {
        let read = || {
            let chain = faded(100, |i| {
                (i > 0).then(|| "thisComp.layer(index - 1).transform.opacity - 0.5".to_owned())
            });
            crate::expression::give_stack_room(16 << 20);
            let whole = opacity(&chain, 99);
            crate::expression::give_stack_room(16 << 10);
            (whole, opacity(&chain, 99))
        };
        let (whole, cut) = on_a_stack(32 << 20, read);
        assert_eq!(whole, 50.5);
        assert!(cut.is_finite() && cut != whole, "{cut}");
    }
}
