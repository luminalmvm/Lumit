use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::group::LayerGroup;
use crate::model::{Composition, Layer};
use crate::time::Rational;

fn ramp(from: f64, to: f64) -> Property {
    let key = |seconds, value| Keyframe {
        time: Rational::new(seconds, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let mut p = Property::fixed(0.0);
    p.animation = Animation::Keyframed(vec![key(0, from), key(10, to)]);
    p
}

fn still(name: &str, x: Property) -> Layer {
    let mut layer = driven_layer(name, "0");
    layer.transform.position_x = x;
    layer.transform.position_y = Property::fixed(0.0);
    layer
}

#[test]
fn an_expression_reads_a_layer_in_a_retimed_group_at_the_moment_it_is_drawn() {
    let inside = still("Inside", ramp(0.0, 100.0));
    let beside = still("Beside", Property::fixed(0.0));
    let mut child = still("Child", Property::fixed(0.0));
    child.parent = Some(inside.id);
    let outside = still("Outside", Property::fixed(0.0));
    let (inner, outer) = (beside.id, outside.id);
    let mut looped = still("Loop", ramp(0.0, 50.0));
    if let Animation::Keyframed(keys) = &mut looped.transform.position_x.animation {
        keys[1].time = Rational::new(5, 1).unwrap();
    }
    let members = vec![inside.id, beside.id, looped.id];
    let (doc, id) = doc_with(vec![inside, beside, looped, child, outside]);
    let mut doc = (*doc).clone();
    let comp: &mut Composition = doc.comp_mut(id).unwrap();
    comp.groups.push(LayerGroup {
        id: Uuid::now_v7(),
        name: "Backwards".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: Some(ramp(10.0, 0.0)),
        members,
        effects: Vec::new(),
    });
    let doc = Arc::new(doc);
    let read = |language, text: &str, layer, comp_time| {
        let mut p = Property::fixed(0.0);
        p.set_animation(Animation::Expression(text.into()));
        p.set_expression_language(language);
        let context = ExpressionContext {
            document: doc.clone(),
            comp: Some(id),
            layer: Some(layer),
            comp_time,
            current_depth: 0,
            inputs: None,
        };
        p.value_at_with_context(comp_time, Arc::new(context))
    };
    let inside = "thisComp.layer(\"Inside\").transform.position";
    let rows = [
        (Language::Rhai, "layer(\"Inside\").x".to_owned(), 80.0),
        (
            Language::Rhai,
            "layer(\"Child\").to_comp([0.0, 0.0])[0]".to_owned(),
            80.0,
        ),
        (Language::JavaScript, format!("{inside}[0]"), 80.0),
        (
            Language::JavaScript,
            format!("{inside}.valueAtTime(4)[0]"),
            60.0,
        ),
        (
            Language::JavaScript,
            format!("{inside}.key(2).value[0]"),
            100.0,
        ),
        (
            Language::JavaScript,
            format!("{inside}.nearestKey(2).index"),
            2.0,
        ),
        (
            Language::JavaScript,
            "thisComp.layer(\"Loop\").transform.position.loopOut(\"cycle\")[0]".to_owned(),
            30.0,
        ),
        (
            Language::JavaScript,
            "thisComp.layer(\"Child\").toComp([0, 0])[0]".to_owned(),
            80.0,
        ),
    ];
    for (language, text, wanted) in rows {
        let got = read(language, &text, outer, 2.0);
        assert!((got - wanted).abs() < 1e-6, "{text}: {got}");
        if wanted == 80.0 {
            let got = read(language, &text, inner, 8.0);
            assert!((got - wanted).abs() < 1e-6, "from inside, {text}: {got}");
        }
    }
}
